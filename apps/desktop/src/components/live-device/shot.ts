/**
 * Where the figure is seen from. Angles in degrees, lengths in millimetres; `up` moves the picture
 * up the canvas by that share of its height.
 */
export interface Shot {
  around: number;
  above: number;
  distance: number;
  x: number;
  z: number;
  up: number;
  field: number;
}

export const DEFAULT_SHOT: Shot = {
  around: 0,
  above: 61,
  distance: 720,
  x: 0,
  z: 3,
  up: 0.005,
  field: 14.5,
};
