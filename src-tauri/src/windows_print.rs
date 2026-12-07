use windows::{
    core::{w, HRESULT, PCWSTR, PWSTR},
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Graphics::Imaging::BitmapEncoder,
    Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream},
    Win32::{
        Foundation::{HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK},
        Graphics::{
            Gdi::{
                CreateDCW, DeleteDC, GetDeviceCaps, SetStretchBltMode, StretchDIBits,
                BITMAPINFO, DEVMODEW, DIB_RGB_COLORS, DM_COPIES, DM_DUPLEX, DM_IN_BUFFER,
                DM_ORIENTATION, DM_OUT_BUFFER, DMDUP_HORIZONTAL, DMDUP_SIMPLEX,
                DMDUP_VERTICAL, DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, HALFTONE, HDC,
                HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, VERTRES,
            },
            Printing::{
                ClosePrinter, DocumentPropertiesW, GetDefaultPrinterW, OpenPrinterW,
                PRINTER_HANDLE,
            },
        },
        Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage},
        System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED},
    },
};

#[derive(Debug, Clone, Default)]
pub struct WindowsPrintOptions {
    pub duplex: Option<String>,
    pub orientation: Option<String>,
    pub copies: Option<u32>,
}

pub struct ParsedBmp<'a> {
    pub width: i32,
    pub abs_height: i32,
    pub bmi_bytes: &'a [u8],
    pub pixels: &'a [u8],
}

/// Validates a Windows BMP byte buffer (BITMAPFILEHEADER + BITMAPINFOHEADER + pixels)
/// and returns slices to the BITMAPINFO header and pixel data.
pub fn parse_bmp_dib(bmp: &[u8]) -> Result<ParsedBmp<'_>, String> {
    if bmp.len() < 54 {
        return Err(format!("BMP buffer too small: {} bytes", bmp.len()));
    }
    if &bmp[0..2] != b"BM" {
        return Err("Invalid BMP signature".to_string());
    }

    let pixel_offset = u32::from_le_bytes([bmp[10], bmp[11], bmp[12], bmp[13]]) as usize;
    if pixel_offset < 54 || pixel_offset >= bmp.len() {
        return Err(format!("Invalid BMP pixel offset: {pixel_offset}"));
    }

    let dib_header_size = u32::from_le_bytes([bmp[14], bmp[15], bmp[16], bmp[17]]) as usize;
    if dib_header_size < 40 || 14 + dib_header_size > bmp.len() {
        return Err(format!("Invalid BMP DIB header size: {dib_header_size}"));
    }

    let width = i32::from_le_bytes([bmp[18], bmp[19], bmp[20], bmp[21]]);
    let raw_height = i32::from_le_bytes([bmp[22], bmp[23], bmp[24], bmp[25]]);
    if width <= 0 || raw_height == 0 {
        return Err(format!("Invalid BMP dimensions: {width}x{raw_height}"));
    }

    let abs_height = raw_height
        .checked_abs()
        .ok_or_else(|| "Invalid BMP height overflow".to_string())?;

    Ok(ParsedBmp {
        width,
        abs_height,
        bmi_bytes: &bmp[14..],
        pixels: &bmp[pixel_offset..],
    })
}

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn new() -> Result<Self, String> {
        let hr: HRESULT = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(format!("CoInitializeEx failed: 0x{:08X}", hr.0 as u32))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct PrinterGuard(PRINTER_HANDLE);

impl Drop for PrinterGuard {
    fn drop(&mut self) {
        if !self.0.Value.is_null() {
            unsafe {
                let _ = ClosePrinter(self.0);
            }
        }
    }
}

struct DcGuard {
    hdc: HDC,
    doc_started: bool,
}

impl Drop for DcGuard {
    fn drop(&mut self) {
        if !self.hdc.is_invalid() {
            unsafe {
                if self.doc_started {
                    let _ = AbortDoc(self.hdc);
                }
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn resolve_default_printer_name() -> Result<String, String> {
    let mut len: u32 = 0;
    unsafe {
        let _ = GetDefaultPrinterW(None, &mut len);
    }
    if len == 0 {
        return Err("No default Windows printer configured".to_string());
    }

    let mut buf = vec![0u16; len as usize];
    let ok = unsafe { GetDefaultPrinterW(Some(PWSTR(buf.as_mut_ptr())), &mut len) };
    if !ok.as_bool() {
        return Err("Failed to retrieve default Windows printer".to_string());
    }

    let nul_pos = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let name = String::from_utf16_lossy(&buf[..nul_pos]);
    if name.trim().is_empty() {
        return Err("Default Windows printer name is empty".to_string());
    }
    Ok(name)
}

fn load_pdf_document(data: &[u8]) -> Result<PdfDocument, String> {
    let stream = InMemoryRandomAccessStream::new().map_err(|e| e.to_string())?;
    let output_stream = stream.GetOutputStreamAt(0).map_err(|e| e.to_string())?;
    let writer = DataWriter::CreateDataWriter(&output_stream).map_err(|e| e.to_string())?;
    writer.WriteBytes(data).map_err(|e| e.to_string())?;
    writer
        .StoreAsync()
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;
    writer
        .FlushAsync()
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;
    // Detach before dropping writer so the underlying stream stays open.
    writer.DetachStream().map_err(|e| e.to_string())?;
    stream.Seek(0).map_err(|e| e.to_string())?;

    PdfDocument::LoadFromStreamAsync(&stream)
        .map_err(|e| format!("Failed to start loading PDF: {e}"))?
        .join()
        .map_err(|e| format!("Failed to load PDF document: {e}"))
}

fn render_page_to_bmp(pdf_doc: &PdfDocument, page_index: u32, target_dpi: f64) -> Result<Vec<u8>, String> {
    let page = pdf_doc
        .GetPage(page_index)
        .map_err(|e| format!("Failed to get PDF page {page_index}: {e}"))?;
    let size = page
        .Size()
        .map_err(|e| format!("Failed to read PDF page {page_index} size: {e}"))?;

    // Windows.Data.Pdf page size is in DIPs (96 DIP = 1 inch).
    let render_w = ((size.Width as f64 / 96.0) * target_dpi).round().max(1.0) as u32;
    let render_h = ((size.Height as f64 / 96.0) * target_dpi).round().max(1.0) as u32;

    let render_opts = PdfPageRenderOptions::new().map_err(|e| e.to_string())?;
    render_opts
        .SetDestinationWidth(render_w)
        .map_err(|e| e.to_string())?;
    render_opts
        .SetDestinationHeight(render_h)
        .map_err(|e| e.to_string())?;
    let bmp_encoder_id = BitmapEncoder::BmpEncoderId().map_err(|e| e.to_string())?;
    render_opts
        .SetBitmapEncoderId(bmp_encoder_id)
        .map_err(|e| e.to_string())?;

    let bmp_stream = InMemoryRandomAccessStream::new().map_err(|e| e.to_string())?;
    page.RenderWithOptionsToStreamAsync(&bmp_stream, &render_opts)
        .map_err(|e| format!("Failed to start rendering page {page_index}: {e}"))?
        .join()
        .map_err(|e| format!("Failed to render page {page_index}: {e}"))?;

    let stream_size = bmp_stream.Size().map_err(|e| e.to_string())?;
    if stream_size == 0 || stream_size > u32::MAX as u64 {
        return Err(format!("Unexpected rendered BMP stream size: {stream_size}"));
    }

    let input_stream = bmp_stream.GetInputStreamAt(0).map_err(|e| e.to_string())?;
    let reader = DataReader::CreateDataReader(&input_stream).map_err(|e| e.to_string())?;
    let loaded = reader
        .LoadAsync(stream_size as u32)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|e| e.to_string())?;

    let mut bytes = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn build_devmode(
    printer_wide: &[u16],
    options: &WindowsPrintOptions,
    first_page_landscape: bool,
) -> Result<Vec<u64>, String> {
    let mut hprinter = PRINTER_HANDLE::default();
    let opened = unsafe {
        OpenPrinterW(
            PCWSTR(printer_wide.as_ptr()),
            &mut hprinter,
            None,
        )
    };
    if opened.is_err() || hprinter.Value.is_null() {
        return Err("Failed to open Windows printer handle".to_string());
    }
    let _printer_guard = PrinterGuard(hprinter);

    let dm_size = unsafe {
        DocumentPropertiesW(
            Some(HWND::default()),
            hprinter,
            PCWSTR(printer_wide.as_ptr()),
            None,
            None,
            0,
        )
    };
    if dm_size <= 0 {
        return Err(format!("Failed to query DEVMODE size (code {dm_size})"));
    }

    let word_len = (dm_size as usize).div_ceil(std::mem::size_of::<u64>());
    let mut dm_buf = vec![0u64; word_len];
    let dm_ptr = dm_buf.as_mut_ptr() as *mut DEVMODEW;

    let res = unsafe {
        DocumentPropertiesW(
            Some(HWND::default()),
            hprinter,
            PCWSTR(printer_wide.as_ptr()),
            Some(dm_ptr),
            None,
            DM_OUT_BUFFER.0,
        )
    };
    if res < 0 {
        return Err(format!("Failed to read printer DEVMODE defaults (code {res})"));
    }

    unsafe {
        let dm = &mut *dm_ptr;

        let target_orientation = match options.orientation.as_deref() {
            Some("landscape") => Some(DMORIENT_LANDSCAPE as i16),
            Some("portrait") => Some(DMORIENT_PORTRAIT as i16),
            _ => Some(if first_page_landscape {
                DMORIENT_LANDSCAPE as i16
            } else {
                DMORIENT_PORTRAIT as i16
            }),
        };
        if let Some(orient) = target_orientation {
            dm.Anonymous1.Anonymous1.dmOrientation = orient;
            dm.dmFields |= DM_ORIENTATION;
        }

        match options.duplex.as_deref() {
            Some("shortEdge") => {
                dm.dmDuplex = DMDUP_HORIZONTAL;
                dm.dmFields |= DM_DUPLEX;
            }
            Some("longEdge") => {
                dm.dmDuplex = DMDUP_VERTICAL;
                dm.dmFields |= DM_DUPLEX;
            }
            Some("simplex") => {
                dm.dmDuplex = DMDUP_SIMPLEX;
                dm.dmFields |= DM_DUPLEX;
            }
            _ => {}
        }

        if let Some(copies) = options.copies {
            if copies > 1 {
                dm.Anonymous1.Anonymous1.dmCopies = copies.min(999) as i16;
                dm.dmFields |= DM_COPIES;
            }
        }
    }

    let merge_res = unsafe {
        DocumentPropertiesW(
            Some(HWND::default()),
            hprinter,
            PCWSTR(printer_wide.as_ptr()),
            Some(dm_ptr),
            Some(dm_ptr),
            DM_IN_BUFFER.0 | DM_OUT_BUFFER.0,
        )
    };
    if merge_res < 0 {
        return Err(format!("Failed to apply printer DEVMODE settings (code {merge_res})"));
    }

    Ok(dm_buf)
}

pub fn print_pdf_windows(
    data: &[u8],
    printer_name: Option<&str>,
    options: &WindowsPrintOptions,
) -> Result<(), String> {
    if data.is_empty() {
        return Err("Cannot print empty PDF data".to_string());
    }

    let _com = ComGuard::new()?;
    let pdf_doc = load_pdf_document(data)?;
    let page_count = pdf_doc
        .PageCount()
        .map_err(|e| format!("Failed to read PDF page count: {e}"))?;
    if page_count == 0 {
        return Err("Cannot print PDF with 0 pages".to_string());
    }

    let first_page = pdf_doc
        .GetPage(0)
        .map_err(|e| format!("Failed to inspect first PDF page: {e}"))?;
    let first_size = first_page
        .Size()
        .map_err(|e| format!("Failed to inspect first PDF page size: {e}"))?;
    let first_page_landscape = first_size.Width > first_size.Height;

    let resolved_printer = match printer_name.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => name.to_string(),
        None => resolve_default_printer_name()?,
    };
    let printer_wide = to_wide_null(&resolved_printer);

    let dm_buf = build_devmode(&printer_wide, options, first_page_landscape)?;
    let dm_ptr = dm_buf.as_ptr() as *const DEVMODEW;

    let hdc = unsafe {
        CreateDCW(
            w!("WINSPOOL"),
            PCWSTR(printer_wide.as_ptr()),
            PCWSTR::null(),
            Some(dm_ptr),
        )
    };
    if hdc.is_invalid() {
        return Err(format!("Failed to create printer device context for '{resolved_printer}'"));
    }

    let mut dc_guard = DcGuard {
        hdc,
        doc_started: false,
    };

    let doc_info = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: w!("PDFCraft Document"),
        lpszOutput: PCWSTR::null(),
        lpszDatatype: PCWSTR::null(),
        fwType: 0,
    };

    let job_id = unsafe { StartDocW(hdc, &doc_info) };
    if job_id <= 0 {
        return Err(format!("StartDocW failed for printer '{resolved_printer}' (code {job_id})"));
    }
    dc_guard.doc_started = true;

    let printable_w = unsafe { GetDeviceCaps(Some(hdc), HORZRES) };
    let printable_h = unsafe { GetDeviceCaps(Some(hdc), VERTRES) };
    if printable_w <= 0 || printable_h <= 0 {
        return Err(format!("Invalid printable area: {printable_w}x{printable_h}"));
    }

    let dpi_x = unsafe { GetDeviceCaps(Some(hdc), LOGPIXELSX) };
    let dpi_y = unsafe { GetDeviceCaps(Some(hdc), LOGPIXELSY) };
    let target_dpi = (dpi_x.max(dpi_y) as f64).clamp(150.0, 300.0);

    for page_index in 0..page_count {
        let bmp_bytes = render_page_to_bmp(&pdf_doc, page_index, target_dpi)?;
        let parsed = parse_bmp_dib(&bmp_bytes)?;

        let start_page_res = unsafe { StartPage(hdc) };
        if start_page_res <= 0 {
            return Err(format!("StartPage failed on page {} (code {start_page_res})", page_index + 1));
        }

        let scale = (printable_w as f64 / parsed.width as f64)
            .min(printable_h as f64 / parsed.abs_height as f64);
        let dest_w = (parsed.width as f64 * scale).round().max(1.0) as i32;
        let dest_h = (parsed.abs_height as f64 * scale).round().max(1.0) as i32;
        let dest_x = (printable_w - dest_w) / 2;
        let dest_y = (printable_h - dest_h) / 2;

        unsafe {
            let _ = SetStretchBltMode(hdc, HALFTONE);
            let bmi_ptr = parsed.bmi_bytes.as_ptr() as *const BITMAPINFO;
            let copied_lines = StretchDIBits(
                hdc,
                dest_x,
                dest_y,
                dest_w,
                dest_h,
                0,
                0,
                parsed.width,
                parsed.abs_height,
                Some(parsed.pixels.as_ptr() as *const _),
                bmi_ptr,
                DIB_RGB_COLORS,
                SRCCOPY,
            );
            if copied_lines == 0 {
                let _ = EndPage(hdc);
                return Err(format!("StretchDIBits failed on page {}", page_index + 1));
            }
            let end_page_res = EndPage(hdc);
            if end_page_res <= 0 {
                return Err(format!("EndPage failed on page {} (code {end_page_res})", page_index + 1));
            }
        }
    }

    let end_doc_res = unsafe { EndDoc(hdc) };
    dc_guard.doc_started = false;
    if end_doc_res <= 0 {
        return Err(format!("EndDoc failed (code {end_doc_res})"));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_minimal_bmp(width: i32, height: i32) -> Vec<u8> {
        let abs_h = height.unsigned_abs() as usize;
        let row_bytes = (width as usize * 4).max(4);
        let pixel_size = row_bytes * abs_h;
        let total_size = 54 + pixel_size;

        let mut buf = vec![0u8; total_size];
        buf[0..2].copy_from_slice(b"BM");
        buf[2..6].copy_from_slice(&(total_size as u32).to_le_bytes());
        buf[10..14].copy_from_slice(&54u32.to_le_bytes());
        buf[14..18].copy_from_slice(&40u32.to_le_bytes());
        buf[18..22].copy_from_slice(&width.to_le_bytes());
        buf[22..26].copy_from_slice(&height.to_le_bytes());
        buf[26..28].copy_from_slice(&1u16.to_le_bytes());
        buf[28..30].copy_from_slice(&32u16.to_le_bytes());
        buf
    }

    fn build_minimal_landscape_pdf() -> Vec<u8> {
        // Minimal valid 1-page landscape PDF (792 x 612 pt = US Letter landscape)
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(
            b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 792 612] >>\nendobj\n",
        );
        let xref_off = pdf.len();
        pdf.extend_from_slice(b"xref\n0 4\n0000000000 65535 f \n");
        pdf.extend_from_slice(format!("{off1:010} 00000 n \n").as_bytes());
        pdf.extend_from_slice(format!("{off2:010} 00000 n \n").as_bytes());
        pdf.extend_from_slice(format!("{off3:010} 00000 n \n").as_bytes());
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref_off}\n%%EOF\n")
                .as_bytes(),
        );
        pdf
    }

    #[test]
    fn parse_bmp_dib_handles_bottom_up_and_top_down() {
        let bottom_up = build_minimal_bmp(4, 3);
        let parsed = parse_bmp_dib(&bottom_up).expect("bottom-up BMP should parse");
        assert_eq!(parsed.width, 4);
        assert_eq!(parsed.abs_height, 3);
        assert_eq!(parsed.pixels.len(), 4 * 4 * 3);

        let top_down = build_minimal_bmp(5, -6);
        let parsed_td = parse_bmp_dib(&top_down).expect("top-down BMP should parse");
        assert_eq!(parsed_td.width, 5);
        assert_eq!(parsed_td.abs_height, 6);
    }

    #[test]
    fn parse_bmp_dib_rejects_invalid_or_truncated_input() {
        assert!(parse_bmp_dib(&[0u8; 10]).is_err());
        let mut bad_magic = build_minimal_bmp(2, 2);
        bad_magic[0] = b'X';
        assert!(parse_bmp_dib(&bad_magic).is_err());
    }

    #[test]
    fn windows_data_pdf_loads_and_renders_to_bmp() {
        let _com = ComGuard::new().expect("COM init should succeed");
        let pdf_bytes = build_minimal_landscape_pdf();
        let doc = load_pdf_document(&pdf_bytes).expect("Windows.Data.Pdf should load minimal PDF");
        assert_eq!(doc.PageCount().unwrap(), 1);

        let page = doc.GetPage(0).unwrap();
        let size = page.Size().unwrap();
        assert!(size.Width > size.Height, "Expected landscape page");

        let bmp = render_page_to_bmp(&doc, 0, 150.0).expect("Page render to BMP should succeed");
        let parsed = parse_bmp_dib(&bmp).expect("Rendered BMP should parse cleanly");
        assert!(parsed.width > parsed.abs_height);
        assert!(!parsed.pixels.is_empty());
    }
}
