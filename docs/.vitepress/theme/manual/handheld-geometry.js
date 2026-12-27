import { orthographic } from './projection.js';

const outline = { width: 396, height: 166, rx: 24 };
const board = { x: 4, y: 4, width: 388, height: 158, rx: 15 };
const lid = 9;
const pcb = 3;
const separation = 158;
const boardDepth = 88;
const base = 14;
export const shell = {
  outline,
  board,
  offsets: {
    '--seam': lid + 'px',
    '--board': lid - pcb + 'px',
    '--back': separation + 'px',
    '--circuit': boardDepth + 'px',
  },
};

export const mounts = [
  [16, 17],
  [378, 17],
  [16, 149],
  [378, 149],
];

// Follow the visible rim between the two vertical tangents of a rounded slab.
// The top surface covers the closing diagonal, including at the far corners.
function wall({ project, scale, tilt }, { x = 0, y = 0, width, height, rx }, depth) {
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
export const keys = { cross: 'M' + cross.join(' ') + 'Z', radius: 17 };

// Extrude only edges facing the viewer, keeping the inner corners open.
function keyWalls({ lift, project, scale }) {
  const [dx, dy] = lift(4);
  const r = keys.radius;
  const tx = project(r, 0)[0] / scale;
  const ty = project(0, r)[0] / scale;
  const crossWall = cross
    .map(([x, y], i) => {
      const [u, v] = cross[(i + 1) % cross.length];
      if (project(u - x, v - y)[0] >= 0) return '';
      return `M${x} ${y}L${u} ${v}l${dx} ${dy}L${x + dx} ${y + dy}Z`;
    })
    .join('');
  return {
    rise: `translate(${dx} ${dy})`,
    crossWall,
    buttonWall: `M${dx - tx} ${dy - ty}L${-tx} ${-ty}A${r} ${r} 0 0 0 ${tx} ${ty}l${dx} ${dy}Z`,
  };
}

const rest = orthographic(0.94, 0.5, 0.6);
const restPitch = Math.asin(rest.tilt);
const restDepth = Math.cos(restPitch);
const [across] = rest.project(1, 0);
const [along] = rest.project(0, 1);
const [midX, midY] = rest.project(outline.width / 2, outline.height / 2, separation / 2);

// Orbit the camera around the middle of the exploded drawing. Keep the
// projected screw axis vertical in local coordinates so the same CSS depth
// animation can assemble the parts at every viewing angle.
export function handheldPose(horizontal = 0, vertical = 0) {
  const yaw = horizontal * 0.19;
  const pitch = restPitch + vertical * 0.13;
  const sinYaw = Math.sin(yaw);
  const cosYaw = Math.cos(yaw);
  const sinPitch = Math.sin(pitch);
  const cosPitch = Math.cos(pitch);

  // z is one unit of travel along a screw, u is perpendicular to it.
  const zx = (-sinYaw * sinPitch) / restDepth;
  const zy = cosPitch / restDepth;
  const depth = Math.hypot(zx, zy);
  const ux = zy / depth;
  const uy = -zx / depth;
  const turn = Math.atan2(sinYaw, cosYaw * cosPitch);
  const a = across * Math.cos(turn) - along * Math.sin(turn);
  const b = along * Math.cos(turn) + across * Math.sin(turn);
  const plane = orthographic(a, b, (sinPitch * cosYaw) / depth);
  const { project, lift } = plane;
  const [mx, my] = project(outline.width / 2, outline.height / 2, separation / 2);
  const x0 = 17 + (midX - ux * mx - zx * my);
  const y0 = 124 + (midY - uy * mx - zy * my);
  function pin(x, y, z) {
    const [u, v] = project(x, y, z);
    return [ux * u + zx * v + x0, uy * u + zy * v + y0];
  }
  return {
    orbit: `matrix(${ux} ${uy} ${zx} ${zy} ${x0} ${y0})`,
    deck: plane.matrix,
    front: `matrix(${project(1, 0)} 0 1 ${project(0, outline.height)})`,
    guides: mounts.map(([x, y]) => `M${project(x, y)}v${separation}`).join(''),
    faceWall: wall(plane, outline, lid),
    boardWall: wall(plane, board, pcb),
    backWall: wall(plane, outline, base),
    chipBase: `translate(${lift(-2.6)})`,
    optionKey: `translate(${lift(1.6)})`,
    keys: keyWalls(plane),
    callouts: [
      { label: 'A', x: 16, y: 49, line: `M${pin(65, 0, 0)}V49H16` },
      { label: 'B', x: 470, y: 128, line: `M${pin(392, 135, boardDepth)}H470V128` },
      { label: 'C', x: 377, y: 353, line: `M${pin(198, 166, separation + base)}V353H377` },
      { label: 'D', x: 44, y: 353, line: `M${pin(0, 58, separation + base)}H17V353H44` },
    ],
  };
}
