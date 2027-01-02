// Releases published before the rename stay downloadable: their repository address, their file
// names and the product ids in their firmware list.

export const OLD_REPO = 'cunilab/Kivori';
export const OLD_BRAND = 'Kivori';

const OLD_PRODUCT_IDS: Record<string, string> = { pip: 'capstan', buoy: 'bobber' };

/** The product id an old release's firmware list means today. */
export function currentProductId(id: string): string {
  return Object.hasOwn(OLD_PRODUCT_IDS, id) ? OLD_PRODUCT_IDS[id] : id;
}

/** Product page addresses used before; old links and waitlist forms still arrive with them. */
export const OLD_SLUGS: Record<string, string> = {
  kivori: 'slm-cp',
  solmarin: 'slm-cp',
  'kv-p1': 'slm-cp',
};

export const OLD_PRODUCT_REDIRECTS = Object.entries(OLD_SLUGS).map(([old, slug]) => ({
  source: `/products/${old}`,
  destination: `/products/${slug}`,
  permanent: true,
}));

/** Whether the release `version` came after the last one under the old name, 0.3.1. */
export function afterRename(version: string): boolean {
  const [major = 0, minor = 0, patch = 0] = version.split('.').map((part) => parseInt(part, 10));
  return major > 0 || minor > 3 || (minor === 3 && patch > 1);
}
