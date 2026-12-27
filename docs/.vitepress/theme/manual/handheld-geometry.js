// Rotate the deck before foreshortening its vertical axis. All distances here
// are SVG units. Positive depth runs straight down the page, along the screws.
const a = 0.94;
const b = 0.5;
const tilt = 0.6;
const scale = Math.hypot(a, b);

export function project(x, y, depth = 0) {
  return [a * x + b * y, (a * y - b * x) * tilt + depth];
}

// Inverse of the deck transform for a vertical lift inside a projected group.
export function lift(rise) {
  const offset = rise / (tilt * scale * scale);
  return [b * offset, -a * offset];
}

const outline = { width: 396, height: 166, rx: 24 };
const board = { x: 4, y: 4, width: 388, height: 158, rx: 15 };
const edge = project(1, 0);
export const deck = `matrix(${edge} ${project(0, 1)} 0 0)`;
export const front = `matrix(${edge} 0 1 ${project(0, outline.height)})`;

// Follow the visible rim between the two vertical tangents of a rounded slab.
// The top surface covers the closing diagonal, including at the far corners.
function wall({ x = 0, y = 0, width, height, rx }, depth) {
  const end = x + width;
  const bottom = y + height;
  const radius = rx * scale;
  const arc = `A${radius} ${radius * tilt} 0 0 0`;
  const [leftX, leftY] = project(x + rx, y + rx);
  const [rightX, rightY] = project(end - rx, bottom - rx, depth);
  return `M${leftX - radius} ${leftY}v${depth}
    ${arc} ${project(x, y + rx, depth)}
    L${project(x, bottom - rx, depth)}
    ${arc} ${project(x + rx, bottom, depth)}
    L${project(end - rx, bottom, depth)}
    ${arc} ${rightX + radius} ${rightY}v${-depth}Z`;
}

const lid = 9;
const pcb = 3;
const separation = 158;
export const shell = {
  outline,
  board,
  faceWall: wall(outline, lid),
  boardWall: wall(board, pcb),
  backWall: wall(outline, 14),
  offsets: { '--seam': lid + 'px', '--board': lid - pcb + 'px', '--back': separation + 'px' },
};

export const mounts = [
  [16, 17],
  [378, 17],
  [16, 149],
  [378, 149],
];
export const guides = mounts.map(([x, y]) => `M${project(x, y)}v${separation}`).join('');

// Extrude the edges facing the viewer. This keeps the inside corners of the
// directional pad intact as the keys lift off their sockets.
const cross = [
  [-11, -34],
  [11, -34],
  [11, -11],
  [34, -11],
  [34, 11],
  [11, 11],
  [11, 34],
  [-11, 34],
  [-11, 11],
  [-34, 11],
  [-34, -11],
  [-11, -11],
];
const [dx, dy] = lift(4);
const r = 17;
const tx = (a * r) / scale;
const ty = (b * r) / scale;
export const keys = {
  rise: `translate(${dx} ${dy})`,
  cross: 'M' + cross.join(' ') + 'Z',
  crossWall: cross
    .map(([x, y], i) => {
      const [u, v] = cross[(i + 1) % cross.length];
      if (project(u - x, v - y)[0] >= 0) return '';
      return `M${x} ${y}L${u} ${v}l${dx} ${dy}L${x + dx} ${y + dy}Z`;
    })
    .join(''),
  radius: r,
  buttonWall: `M${dx - tx} ${dy - ty}L${-tx} ${-ty}A${r} ${r} 0 0 0 ${tx} ${ty}l${dx} ${dy}Z`,
};
