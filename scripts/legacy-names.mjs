// Where firmware lived and how it was tagged under earlier names; it stays one release lineage.

/** Tag prefixes an earlier id gave a product's firmware, newest first. */
export const LEGACY_FIRMWARE_TAG_PREFIXES = {
  capstan: ['fw-pip-v', 'fw-pala-v'],
  bobber: ['fw-buoy-v'],
};

/** Earlier homes of a product's firmware crate, so history before a folder move still counts. */
export const LEGACY_FIRMWARE_DIRS = {
  capstan: ['firmware/pip/', 'firmware/pala/', 'firmware/desk-buddy/', 'firmware/esp32-c3/'],
  bobber: ['firmware/buoy/'],
};

/**
 * What the first release under the new name says about the old app, ahead of its notes; the old name
 * was published up to 0.3.x. An installed Kivori shows it in its own update window.
 */
export function renameNote(previous) {
  if (!/^0\.[0-3]\./.test(previous)) return '';
  return `### Kivori is now Solmarin

On Windows, updating replaces Kivori. If you installed Kivori in a folder of your own, Solmarin goes into a folder named Solmarin beside it. On a Mac, quit Kivori and move it to the Bin: installing Solmarin does not remove it. Your settings are copied on the first start.

`;
}
