import { describe, it, expect } from 'vitest';
import { PDFDocument, PDFBool, PDFDict, PDFName, degrees } from 'pdf-lib';
import {
  applyPdfDuplexPreference,
  readPdfPrintPreferences,
} from '@/lib/pdf/print-preferences';
import { createBooklet } from '@/lib/pdf/processors/booklet';

describe('print-preferences', () => {
  it('writes and reads DuplexFlipShortEdge, DuplexFlipLongEdge, and Simplex preferences', async () => {
    for (const [pdfName, expectedMode] of [
      ['DuplexFlipShortEdge', 'shortEdge'],
      ['DuplexFlipLongEdge', 'longEdge'],
      ['Simplex', 'simplex'],
    ] as const) {
      const doc = await PDFDocument.create();
      doc.addPage([792, 612]);
      applyPdfDuplexPreference(doc, pdfName);
      const bytes = await doc.save();

      const prefs = await readPdfPrintPreferences(bytes);
      expect(prefs.duplex).toBe(expectedMode);
      expect(prefs.rawDuplex).toBe(pdfName);
      expect(prefs.pageCount).toBe(1);
    }
  });

  it('preserves existing ViewerPreferences entries when setting /Duplex', async () => {
    const doc = await PDFDocument.create();
    doc.addPage([612, 792]);
    const existingPrefs = doc.context.obj({
      FitWindow: PDFBool.True,
    });
    doc.catalog.set(PDFName.of('ViewerPreferences'), existingPrefs);

    applyPdfDuplexPreference(doc, 'DuplexFlipShortEdge');
    const bytes = await doc.save();

    const reloaded = await PDFDocument.load(bytes);
    const vp = reloaded.catalog.lookupMaybe(PDFName.of('ViewerPreferences'), PDFDict);
    expect(vp).toBeDefined();
    expect(vp?.get(PDFName.of('FitWindow'))).toBe(PDFBool.True);
    expect(vp?.lookupMaybe(PDFName.of('Duplex'), PDFName)?.asString()).toBe('/DuplexFlipShortEdge');
  });

  it('returns default duplex when ViewerPreferences is absent and detects page orientation including rotation', async () => {
    // Landscape page (792 x 612)
    const landscapeDoc = await PDFDocument.create();
    landscapeDoc.addPage([792, 612]);
    const landscapePrefs = await readPdfPrintPreferences(await landscapeDoc.save());
    expect(landscapePrefs.duplex).toBe('default');
    expect(landscapePrefs.isLandscapeFirstPage).toBe(true);
    expect(landscapePrefs.orientation).toBe('landscape');

    // Portrait page (612 x 792)
    const portraitDoc = await PDFDocument.create();
    portraitDoc.addPage([612, 792]);
    const portraitPrefs = await readPdfPrintPreferences(await portraitDoc.save());
    expect(portraitPrefs.isLandscapeFirstPage).toBe(false);
    expect(portraitPrefs.orientation).toBe('portrait');

    // Portrait page rotated 90 degrees -> effective landscape
    const rotatedDoc = await PDFDocument.create();
    const rotatedPage = rotatedDoc.addPage([612, 792]);
    rotatedPage.setRotation(degrees(90));
    const rotatedPrefs = await readPdfPrintPreferences(await rotatedDoc.save());
    expect(rotatedPrefs.isLandscapeFirstPage).toBe(true);
    expect(rotatedPrefs.orientation).toBe('landscape');
  });

  it('falls back safely on empty or malformed input', async () => {
    expect(await readPdfPrintPreferences(new Uint8Array([]))).toEqual({
      duplex: 'default',
      orientation: 'auto',
      pageCount: 0,
      isLandscapeFirstPage: false,
    });

    expect(
      await readPdfPrintPreferences(new Uint8Array([1, 2, 3, 4, 5]))
    ).toEqual({
      duplex: 'default',
      orientation: 'auto',
      pageCount: 0,
      isLandscapeFirstPage: false,
    });
  });

  it('tags BookletPDFProcessor output with /DuplexFlipShortEdge on landscape sheets', async () => {
    const srcDoc = await PDFDocument.create();
    for (let i = 0; i < 4; i++) {
      const page = srcDoc.addPage([612, 792]);
      page.drawText(`Page ${i + 1}`, { x: 50, y: 700, size: 18 });
    }
    const srcBytes = await srcDoc.save();
    const arrayBuffer = srcBytes.buffer.slice(
      srcBytes.byteOffset,
      srcBytes.byteOffset + srcBytes.byteLength
    ) as ArrayBuffer;
    const inputFile = new File([arrayBuffer], 'lesson.pdf', {
      type: 'application/pdf',
    });
    Object.defineProperty(inputFile, 'arrayBuffer', {
      value: async () => arrayBuffer,
    });

    const result = await createBooklet(inputFile, {
      gridMode: '1x2',
      paperSize: 'letter',
      orientation: 'auto',
    });

    expect(result.error).toBeUndefined();
    expect(result.success).toBe(true);
    expect(result.result).toBeInstanceOf(Blob);

    const prefs = await readPdfPrintPreferences(result.result as Blob);
    expect(prefs.duplex).toBe('shortEdge');
    expect(prefs.rawDuplex).toBe('DuplexFlipShortEdge');
    expect(prefs.isLandscapeFirstPage).toBe(true);
  });
});
