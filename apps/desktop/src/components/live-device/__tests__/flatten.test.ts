import { describe, expect, it } from 'vitest';
import { onto } from '../flatten';

/** Where the transform puts a point of the element, as the browser would work it out. */
function place(transform: string, x: number, y: number): [number, number] {
  const m = transform.slice(9, -1).split(',').map(Number);
  const w = m[3]! * x + m[7]! * y + m[15]!;
  return [(m[0]! * x + m[4]! * y + m[12]!) / w, (m[1]! * x + m[5]! * y + m[13]!) / w];
}

describe('onto', () => {
  it('puts the corners of the element on the four points, in perspective', () => {
    const points = [
      { x: 110, y: 80 },
      { x: 290, y: 84 },
      { x: 320, y: 260 },
      { x: 90, y: 250 },
    ] as const;
    const transform = onto(360, points);
    for (const [index, [x, y]] of [
      [0, 0],
      [360, 0],
      [360, 360],
      [0, 360],
    ].entries()) {
      const [left, top] = place(transform, x!, y!);
      expect(left).toBeCloseTo(points[index]!.x, 1);
      expect(top).toBeCloseTo(points[index]!.y, 1);
    }
  });
});
