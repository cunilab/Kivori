// The brand art has one source: the SVGs at the repo root (`@brand` alias, see vite.config.ts). The
// app icon is Asa on her navy tile; the mascot is the bare star the firmware draws. `?no-inline`
// keeps the small icon a file of its own, like the mascot.
export { default as brandIconUrl } from '@brand/icon/solmarin-icon.svg?no-inline';
export { default as mascotUrl } from '@brand/mascot.svg?url';
