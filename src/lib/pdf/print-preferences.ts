/**
 * PDF Print Preferences Helper
 *
 * Reads and writes PDF /ViewerPreferences /Duplex metadata and inspects
 * the first page dimensions/rotation to suggest print defaults.
 */

import { PDFDocument, PDFDict, PDFName } from 'pdf-lib';

export type PrintDuplexMode = 'default' | 'simplex' | 'longEdge' | 'shortEdge';
export type PrintOrientation = 'auto' | 'portrait' | 'landscape';
export type PdfDuplexPreferenceName = 'Simplex' | 'DuplexFlipLongEdge' | 'DuplexFlipShortEdge';

export interface PdfPrintPreferences {
  duplex: PrintDuplexMode;
  rawDuplex?: PdfDuplexPreferenceName;
  orientation: PrintOrientation;
  pageCount: number;
  isLandscapeFirstPage: boolean;
}

const DEFAULT_PREFERENCES: PdfPrintPreferences = {
  duplex: 'default',
  orientation: 'auto',
  pageCount: 0,
  isLandscapeFirstPage: false,
};

async function toUint8Array(fileData: Blob | Uint8Array): Promise<Uint8Array> {
  if (fileData instanceof Uint8Array) {
    return fileData;
  }
  if (typeof fileData.arrayBuffer === 'function') {
    const buffer = await fileData.arrayBuffer();
    return new Uint8Array(buffer);
  }
  if (typeof FileReader !== 'undefined') {
    const buffer = await new Promise<ArrayBuffer>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(reader.result as ArrayBuffer);
      reader.onerror = () => reject(reader.error ?? new Error('Failed to read Blob'));
      reader.readAsArrayBuffer(fileData);
    });
    return new Uint8Array(buffer);
  }
  if (typeof Response !== 'undefined') {
    const buffer = await new Response(fileData).arrayBuffer();
    return new Uint8Array(buffer);
  }
  throw new Error('Unable to read binary data from Blob');
}

/**
 * Writes /ViewerPreferences << /Duplex /<mode> >> onto a pdf-lib PDFDocument catalog
 * without overwriting any existing ViewerPreferences entries.
 */
export function applyPdfDuplexPreference(
  doc: PDFDocument,
  duplex: PdfDuplexPreferenceName
): void {
  const viewerPrefsKey = PDFName.of('ViewerPreferences');
  let viewerPrefs = doc.catalog.lookupMaybe(viewerPrefsKey, PDFDict);
  if (!viewerPrefs) {
    viewerPrefs = doc.context.obj({});
    doc.catalog.set(viewerPrefsKey, viewerPrefs);
  }
  viewerPrefs.set(PDFName.of('Duplex'), PDFName.of(duplex));
}

/**
 * Inspects a PDF's /ViewerPreferences -> /Duplex entry and first page geometry.
 */
export async function readPdfPrintPreferences(
  fileData: Blob | Uint8Array
): Promise<PdfPrintPreferences> {
  try {
    const bytes = await toUint8Array(fileData);
    if (bytes.byteLength === 0) {
      return { ...DEFAULT_PREFERENCES };
    }

    const doc = await PDFDocument.load(bytes, {
      ignoreEncryption: true,
      updateMetadata: false,
    });

    let duplex: PrintDuplexMode = 'default';
    let rawDuplex: PdfDuplexPreferenceName | undefined;

    const viewerPrefs = doc.catalog.lookupMaybe(
      PDFName.of('ViewerPreferences'),
      PDFDict
    );
    if (viewerPrefs) {
      const duplexEntry = viewerPrefs.lookupMaybe(PDFName.of('Duplex'), PDFName);
      if (duplexEntry) {
        const encoded = duplexEntry.asString();
        const name = encoded.startsWith('/') ? encoded.slice(1) : encoded;
        if (name === 'DuplexFlipShortEdge') {
          duplex = 'shortEdge';
          rawDuplex = 'DuplexFlipShortEdge';
        } else if (name === 'DuplexFlipLongEdge') {
          duplex = 'longEdge';
          rawDuplex = 'DuplexFlipLongEdge';
        } else if (name === 'Simplex') {
          duplex = 'simplex';
          rawDuplex = 'Simplex';
        }
      }
    }

    const pageCount = doc.getPageCount();
    let isLandscapeFirstPage = false;
    let orientation: PrintOrientation = 'auto';

    if (pageCount > 0) {
      const firstPage = doc.getPage(0);
      const { width, height } = firstPage.getSize();
      const angle = ((firstPage.getRotation().angle % 360) + 360) % 360;
      const effectiveWidth = angle === 90 || angle === 270 ? height : width;
      const effectiveHeight = angle === 90 || angle === 270 ? width : height;
      isLandscapeFirstPage = effectiveWidth > effectiveHeight;
      orientation = isLandscapeFirstPage ? 'landscape' : 'portrait';
    }

    return {
      duplex,
      rawDuplex,
      orientation,
      pageCount,
      isLandscapeFirstPage,
    };
  } catch {
    return { ...DEFAULT_PREFERENCES };
  }
}
