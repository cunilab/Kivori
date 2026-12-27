import type { Point } from './stage';

/**
 * The CSS transform that lays a square element of `size` pixels onto four points of the canvas
 * (top left, top right, bottom right, bottom left), in perspective. This is how a screen that is
 * drawn by the page, with its own text and animation, sits on the 3D figure.
 */
export function onto(size: number, [a, b, c, d]: readonly [Point, Point, Point, Point]): string {
  const x1 = b.x - c.x;
  const x2 = d.x - c.x;
  const x3 = a.x - b.x + c.x - d.x;
  const y1 = b.y - c.y;
  const y2 = d.y - c.y;
  const y3 = a.y - b.y + c.y - d.y;
  const area = x1 * y2 - x2 * y1 || 1;
  const g = (x3 * y2 - x2 * y3) / area;
  const h = (x1 * y3 - x3 * y1) / area;
  const across = [b.x - a.x + g * b.x, b.y - a.y + g * b.y, 0, g].map((value) => value / size);
  const down = [d.x - a.x + h * d.x, d.y - a.y + h * d.y, 0, h].map((value) => value / size);
  const cells = [...across, ...down, 0, 0, 1, 0, a.x, a.y, 0, 1];
  return `matrix3d(${cells.map((value) => Number(value.toFixed(8))).join(',')})`;
}
