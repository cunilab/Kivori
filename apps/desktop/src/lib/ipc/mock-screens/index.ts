// The browser cannot run the device renderer, so the mock shows example pictures it drew from the
// mock's sample accounts. A file is named after its screen and, where the picture names one account,
// that account. Renew them after the device screens or the sample accounts change:
// cargo test -p solmarin-desktop write_example_pictures -- --ignored

import type { BobberScreenId, ScreenPreview } from '../types';

const files = import.meta.glob<string>('./*.png', {
  eager: true,
  query: '?url',
  import: 'default',
});

/** An example by file name, or `undefined` where none was drawn. */
export const mockPicture = (name: string): string | undefined => files[`./${name}.png`];

export function mockGetPreviewScreen(
  screen: BobberScreenId,
  account: string | null,
): ScreenPreview {
  // The next account is drawn as its sea, and with none left as the list.
  const named = screen === 'next' ? (account ? 'level' : 'all') : screen;
  return { example: mockPicture(`${named}-${account}`) ?? mockPicture(named) ?? '' };
}
