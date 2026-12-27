export function pickFontSize(cols, rows, availWidth, availHeight) {
  const maxByW = availWidth > 0 && cols > 0
    ? Math.floor(((availWidth - 68) / (cols * 0.605)) * 2) / 2
    : 15;
  const maxByH = availHeight > 0 && rows > 0
    ? Math.floor(((availHeight - 136) / (rows * 1.18)) * 2) / 2
    : 15;
  return Math.max(9.5, Math.min(15.5, maxByW, maxByH));
}

/**
 * Convert available terminal viewport inner pixels into clamped fit grid dimensions.
 */
export function computeFitGridSize(
  availW,
  availH,
  cellW,
  cellH,
  { minCols = 48, maxCols = 220, minRows = 16, maxRows = 72 } = {},
) {
  const safeCellW = cellW > 1 ? cellW : 8.2;
  const safeCellH = cellH > 1 ? cellH : 16;
  const cols = Math.floor(availW / safeCellW);
  const rows = Math.floor(availH / safeCellH);
  return {
    cols: Math.max(minCols, Math.min(maxCols, cols)),
    rows: Math.max(minRows, Math.min(maxRows, rows)),
  };
}

/**
 * Convert a dragged stage viewport pixel size into clamped terminal grid dimensions.
 */
export function computeDragGridSize(
  pixelW,
  pixelH,
  cellW,
  cellH,
  { minCols = 48, maxCols = 180, minRows = 16, maxRows = 56, padX = 24, padY = 20 } = {},
) {
  const safeCellW = cellW > 1 ? cellW : 8;
  const safeCellH = cellH > 1 ? cellH : 16;
  const cols = Math.round((pixelW - padX) / safeCellW);
  const rows = Math.round((pixelH - padY) / safeCellH);
  return {
    cols: Math.max(minCols, Math.min(maxCols, cols)),
    rows: Math.max(minRows, Math.min(maxRows, rows)),
  };
}

/**
 * Update terminal font size for a fixed-grid preset and resize the terminal
 * ONLY when `cols` or `rows` actually changed. Never invokes `resize` when
 * the grid dimensions are unchanged, preventing redundant `tui_resize` IPC
 * on window resizes or source-drawer toggles.
 */
export function applyFixedGridLayout(term, nextCols, nextRows, hostWidth, hostHeight) {
  const fontSize = pickFontSize(nextCols, nextRows, hostWidth, hostHeight);
  if (Math.abs((term.options.fontSize || 13.5) - fontSize) >= 0.25) {
    term.options.fontSize = fontSize;
  }
  if (term.cols !== nextCols || term.rows !== nextRows) {
    term.resize(nextCols, nextRows);
    return true;
  }
  return false;
}
