'use client';

import React, { useEffect, useState } from 'react';
import { Printer, X, Loader2, BookOpen, FileText, AlertCircle } from 'lucide-react';
import { Button } from '@/components/ui/Button';
import {
  getSystemPrinters,
  printPdfFile,
  type SystemPrinter,
} from '@/lib/tauri-bridge';
import {
  readPdfPrintPreferences,
  type PrintDuplexMode,
  type PrintOrientation,
} from '@/lib/pdf/print-preferences';

export interface StudioPrintModalProps {
  isOpen: boolean;
  onClose: () => void;
  blob: Blob | null;
  fileName: string;
  locale?: string;
  onNotify: (type: 'success' | 'error', message: string) => void;
}

export function StudioPrintModal({
  isOpen,
  onClose,
  blob,
  fileName,
  locale = 'en',
  onNotify,
}: StudioPrintModalProps) {
  const isZh = locale.toLowerCase().startsWith('zh');

  const [printers, setPrinters] = useState<SystemPrinter[]>([]);
  const [selectedPrinter, setSelectedPrinter] = useState<string>('');
  const [duplex, setDuplex] = useState<PrintDuplexMode>('default');
  const [orientation, setOrientation] = useState<PrintOrientation>('auto');
  const [copies, setCopies] = useState<number>(1);
  const [detectedDuplex, setDetectedDuplex] = useState<PrintDuplexMode>('default');
  const [isLoadingMeta, setIsLoadingMeta] = useState<boolean>(false);
  const [isPrinting, setIsPrinting] = useState<boolean>(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  useEffect(() => {
    if (!isOpen || !blob) return;

    let cancelled = false;
    setIsLoadingMeta(true);
    setErrorMessage(null);
    setCopies(1);

    Promise.all([getSystemPrinters(), readPdfPrintPreferences(blob)])
      .then(([printerList, prefs]) => {
        if (cancelled) return;
        setPrinters(printerList);
        const defaultPrinter =
          printerList.find((p) => p.is_default)?.name ?? printerList[0]?.name ?? '';
        setSelectedPrinter(defaultPrinter);

        setDetectedDuplex(prefs.duplex);
        setDuplex(prefs.duplex);
        if (prefs.duplex === 'shortEdge' && prefs.isLandscapeFirstPage) {
          setOrientation('landscape');
        } else {
          setOrientation('auto');
        }
      })
      .catch(() => {
        if (cancelled) return;
        setPrinters([]);
        setSelectedPrinter('');
        setDetectedDuplex('default');
        setDuplex('default');
        setOrientation('auto');
      })
      .finally(() => {
        if (!cancelled) {
          setIsLoadingMeta(false);
        }
      });

    return () => {
      cancelled = true;
    };
  }, [isOpen, blob]);

  useEffect(() => {
    if (!isOpen) return;
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !isPrinting) {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', handleKeyDown, true);
    return () => window.removeEventListener('keydown', handleKeyDown, true);
  }, [isOpen, isPrinting, onClose]);

  if (!isOpen || !blob) return null;

  const handleApplyBookletPreset = () => {
    setDuplex('shortEdge');
    setOrientation('landscape');
  };

  const handleApplyStandardPreset = () => {
    setDuplex('simplex');
    setOrientation('auto');
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!blob || isPrinting) return;

    setIsPrinting(true);
    setErrorMessage(null);

    try {
      const normalizedCopies = Math.max(1, Math.min(99, Number.isFinite(copies) ? copies : 1));
      const result = await printPdfFile(blob, {
        printerName: selectedPrinter || undefined,
        duplex,
        orientation,
        copies: normalizedCopies,
      });

      if (result.success) {
        onNotify('success', isZh ? '已发送打印任务' : 'Print job sent');
        onClose();
      } else {
        const msg = result.error || (isZh ? '打印触发失败' : 'Failed to trigger print');
        setErrorMessage(msg);
        onNotify('error', msg);
      }
    } catch (err: unknown) {
      const msg =
        err instanceof Error
          ? err.message
          : isZh
          ? '打印触发失败'
          : 'Failed to trigger print';
      setErrorMessage(msg);
      onNotify('error', msg);
    } finally {
      setIsPrinting(false);
    }
  };

  const getDetectedDuplexLabel = (mode: PrintDuplexMode) => {
    switch (mode) {
      case 'shortEdge':
        return isZh ? '双面打印（短边翻转 / 小册子）' : 'Two-Sided (Short-Edge)';
      case 'longEdge':
        return isZh ? '双面打印（长边翻转）' : 'Two-Sided (Long-Edge)';
      case 'simplex':
        return isZh ? '单面打印' : 'Single-Sided';
      default:
        return '';
    }
  };

  return (
    <div
      data-testid="studio-print-modal"
      role="dialog"
      aria-modal="true"
      aria-labelledby="studio-print-modal-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-xs p-4 animate-in fade-in duration-150"
    >
      <form
        onSubmit={handleSubmit}
        className="w-full max-w-md rounded-2xl border border-[hsl(var(--color-border))] bg-[hsl(var(--color-card))] p-6 shadow-2xl space-y-4"
      >
        {/* Header */}
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-2.5 min-w-0">
            <div className="p-2 rounded-xl bg-[hsl(var(--color-primary)/0.12)] text-[hsl(var(--color-primary))] shrink-0">
              <Printer className="w-5 h-5" />
            </div>
            <div className="min-w-0">
              <h3
                id="studio-print-modal-title"
                className="text-base font-bold text-[hsl(var(--color-foreground))]"
              >
                {isZh ? '打印文档' : 'Print Document'}
              </h3>
              <p className="text-xs text-[hsl(var(--color-muted-foreground))] truncate">
                {fileName}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            disabled={isPrinting}
            aria-label={isZh ? '关闭打印窗口' : 'Close print dialog'}
            className="p-1.5 rounded-lg text-[hsl(var(--color-muted-foreground))] hover:text-[hsl(var(--color-foreground))] hover:bg-[hsl(var(--color-muted))] transition-colors disabled:opacity-50"
          >
            <X className="w-4 h-4" />
          </button>
        </div>

        {/* Detected PDF /Duplex Preference Banner */}
        {detectedDuplex !== 'default' && (
          <div
            data-testid="studio-print-detected-duplex"
            className="px-3 py-2 rounded-xl bg-[hsl(var(--color-primary)/0.1)] border border-[hsl(var(--color-primary)/0.25)] text-xs text-[hsl(var(--color-foreground))] flex items-center gap-2"
          >
            <BookOpen className="w-3.5 h-3.5 text-[hsl(var(--color-primary))] shrink-0" />
            <span>
              {isZh ? '已检测到 PDF 打印偏好: ' : 'PDF preference detected: '}
              <strong className="font-semibold">{getDetectedDuplexLabel(detectedDuplex)}</strong>
            </span>
          </div>
        )}

        {/* Quick Presets */}
        <div className="space-y-1.5">
          <span className="text-[11px] font-semibold uppercase tracking-wider text-[hsl(var(--color-muted-foreground))]">
            {isZh ? '快捷预设' : 'Quick Presets'}
          </span>
          <div className="grid grid-cols-2 gap-2">
            <button
              type="button"
              data-testid="studio-print-preset-booklet"
              onClick={handleApplyBookletPreset}
              className={`flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl border text-xs font-medium transition-all ${
                duplex === 'shortEdge' && orientation === 'landscape'
                  ? 'border-[hsl(var(--color-primary))] bg-[hsl(var(--color-primary)/0.12)] text-[hsl(var(--color-primary))] font-semibold'
                  : 'border-[hsl(var(--color-border))] bg-[hsl(var(--color-background))] text-[hsl(var(--color-foreground))] hover:bg-[hsl(var(--color-muted))]'
              }`}
            >
              <BookOpen className="w-3.5 h-3.5 shrink-0" />
              <span>{isZh ? '小册子 (短边横向)' : 'Booklet (Short-Edge)'}</span>
            </button>
            <button
              type="button"
              data-testid="studio-print-preset-standard"
              onClick={handleApplyStandardPreset}
              className={`flex items-center justify-center gap-1.5 px-3 py-2 rounded-xl border text-xs font-medium transition-all ${
                duplex === 'simplex' && orientation === 'auto'
                  ? 'border-[hsl(var(--color-primary))] bg-[hsl(var(--color-primary)/0.12)] text-[hsl(var(--color-primary))] font-semibold'
                  : 'border-[hsl(var(--color-border))] bg-[hsl(var(--color-background))] text-[hsl(var(--color-foreground))] hover:bg-[hsl(var(--color-muted))]'
              }`}
            >
              <FileText className="w-3.5 h-3.5 shrink-0" />
              <span>{isZh ? '标准单面' : 'Standard (Single)'}</span>
            </button>
          </div>
        </div>

        {/* Printer Selector */}
        <div className="space-y-1.5">
          <label
            htmlFor="studio-print-printer-select"
            className="text-xs font-medium text-[hsl(var(--color-foreground))] block"
          >
            {isZh ? '打印机' : 'Printer'}
          </label>
          <select
            id="studio-print-printer-select"
            data-testid="studio-print-printer-select"
            value={selectedPrinter}
            onChange={(e) => setSelectedPrinter(e.target.value)}
            disabled={isLoadingMeta || printers.length === 0}
            className="w-full px-3 py-2 text-xs rounded-xl border border-[hsl(var(--color-border))] bg-[hsl(var(--color-background))] text-[hsl(var(--color-foreground))] disabled:opacity-60"
          >
            {printers.length === 0 ? (
              <option value="">
                {isLoadingMeta
                  ? isZh
                    ? '正在检测打印机...'
                    : 'Detecting printers...'
                  : isZh
                  ? '系统默认打印机'
                  : 'System Default Printer'}
              </option>
            ) : (
              printers.map((printer) => (
                <option key={printer.name} value={printer.name}>
                  {printer.name}
                  {printer.is_default ? (isZh ? ' (默认)' : ' (Default)') : ''}
                </option>
              ))
            )}
          </select>
        </div>

        {/* Duplex Mode */}
        <div className="space-y-1.5">
          <label
            htmlFor="studio-print-duplex-select"
            className="text-xs font-medium text-[hsl(var(--color-foreground))] block"
          >
            {isZh ? '双面打印' : 'Two-Sided (Duplex)'}
          </label>
          <select
            id="studio-print-duplex-select"
            data-testid="studio-print-duplex-select"
            value={duplex}
            onChange={(e) => setDuplex(e.target.value as PrintDuplexMode)}
            className="w-full px-3 py-2 text-xs rounded-xl border border-[hsl(var(--color-border))] bg-[hsl(var(--color-background))] text-[hsl(var(--color-foreground))]"
          >
            <option value="default">{isZh ? '跟随打印机默认' : 'Printer Default'}</option>
            <option value="simplex">{isZh ? '单面打印' : 'Single-Sided'}</option>
            <option value="longEdge">{isZh ? '双面打印（长边翻转）' : 'Two-Sided (Long Edge)'}</option>
            <option value="shortEdge">
              {isZh ? '双面打印（短边翻转 / 小册子）' : 'Two-Sided (Short Edge / Booklet)'}
            </option>
          </select>
        </div>

        {/* Orientation & Copies */}
        <div className="grid grid-cols-3 gap-3 items-end">
          <div className="col-span-2 space-y-1.5">
            <span className="text-xs font-medium text-[hsl(var(--color-foreground))] block">
              {isZh ? '页面方向' : 'Orientation'}
            </span>
            <div className="grid grid-cols-3 gap-1.5">
              {(
                [
                  { id: 'auto', label: isZh ? '自动' : 'Auto' },
                  { id: 'portrait', label: isZh ? '纵向' : 'Portrait' },
                  { id: 'landscape', label: isZh ? '横向' : 'Landscape' },
                ] as const
              ).map((item) => (
                <button
                  key={item.id}
                  type="button"
                  data-testid={`studio-print-orientation-${item.id}`}
                  aria-pressed={orientation === item.id}
                  onClick={() => setOrientation(item.id)}
                  className={`py-1.5 px-2 rounded-lg border text-xs font-medium transition-all ${
                    orientation === item.id
                      ? 'border-[hsl(var(--color-primary))] bg-[hsl(var(--color-primary))] text-white font-semibold'
                      : 'border-[hsl(var(--color-border))] bg-[hsl(var(--color-background))] text-[hsl(var(--color-muted-foreground))] hover:text-[hsl(var(--color-foreground))]'
                  }`}
                >
                  {item.label}
                </button>
              ))}
            </div>
          </div>

          <div className="space-y-1.5">
            <label
              htmlFor="studio-print-copies-input"
              className="text-xs font-medium text-[hsl(var(--color-foreground))] block"
            >
              {isZh ? '份数' : 'Copies'}
            </label>
            <input
              id="studio-print-copies-input"
              data-testid="studio-print-copies-input"
              type="number"
              min={1}
              max={99}
              value={copies}
              onChange={(e) => {
                const parsed = parseInt(e.target.value, 10);
                setCopies(Number.isNaN(parsed) ? 1 : Math.max(1, Math.min(99, parsed)));
              }}
              className="w-full px-3 py-1.5 text-xs rounded-lg border border-[hsl(var(--color-border))] bg-[hsl(var(--color-background))] text-[hsl(var(--color-foreground))]"
            />
          </div>
        </div>

        {/* Inline Error */}
        {errorMessage && (
          <div
            role="alert"
            className="px-3 py-2 rounded-xl bg-red-500/10 border border-red-500/30 text-xs text-red-600 dark:text-red-400 flex items-center gap-2"
          >
            <AlertCircle className="w-4 h-4 shrink-0" />
            <span>{errorMessage}</span>
          </div>
        )}

        {/* Footer */}
        <div className="pt-2 flex items-center justify-end gap-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            onClick={onClose}
            disabled={isPrinting}
            className="text-xs"
          >
            {isZh ? '取消' : 'Cancel'}
          </Button>
          <Button
            type="submit"
            variant="primary"
            size="sm"
            data-testid="studio-print-submit-btn"
            disabled={isPrinting}
            className="text-xs gap-1.5"
          >
            {isPrinting ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Printer className="w-3.5 h-3.5" />
            )}
            <span>{isPrinting ? (isZh ? '正在打印...' : 'Printing...') : isZh ? '打印' : 'Print'}</span>
          </Button>
        </div>
      </form>
    </div>
  );
}
