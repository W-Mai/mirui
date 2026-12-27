// Rotate in the drawing plane, then foreshorten its vertical axis. The frame
// diagram uses CSS units, the handheld uses SVG units. Depth is in screen units.
export function orthographic(a, b, tilt) {
  const scale = Math.hypot(a, b);
  const det = tilt * scale * scale;
  const project = (x, y, depth = 0) => [a * x + b * y, (a * y - b * x) * tilt + depth];
  const lift = (rise) => [(b * rise) / det, (-a * rise) / det];
  const matrix = `matrix(${project(1, 0)},${project(0, 1)},0,0)`;
  const inverse = `matrix(${(a * tilt) / det},${(b * tilt) / det},${lift(-1)},0,0)`;
  return { project, lift, matrix, inverse, scale, tilt };
}
