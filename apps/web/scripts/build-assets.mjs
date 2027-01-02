// Build-time image pipeline, run by `predev`/`prebuild`/`preview` through bun (it imports the TS content).
// Nothing here ships in the Worker: it writes static files into the gitignored public/generated/.
// Share images: 1200x630 PNGs per product plus default.png, composed with satori (text becomes
// paths, so no font is needed at rasterise time) and rasterised with sharp. Rendering these at
// request time with ImageResponse bloats the Worker with the resvg wasm and 500s on prerender.
import { mkdir, readFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import sharp from 'sharp';
import satori from 'satori';
import { getProducts } from '../content/products/index.ts';
import { PRODUCT_STATUS_LABEL } from '../lib/product-labels.ts';

const WEB_ROOT = fileURLToPath(new URL('..', import.meta.url));
const REPO_ROOT = fileURLToPath(new URL('../../..', import.meta.url));
const OUT = `${WEB_ROOT}public/generated`;

const NAVY = '#0b1220';
const FOAM = '#f9f7f2';
const SEA = '#55b4e4';
const DEEP_SEA = '#04383d';
const SEA_EDGE = '#47b9b5';
// The brand's sea along the bottom of every share picture: water under one wave line.
const WAVE = 'M0 30 Q100 8 200 30 T400 30 T600 30 T800 30 T1000 30 T1200 30';
const SEA_URI = `data:image/svg+xml;base64,${Buffer.from(
  `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="110" viewBox="0 0 1200 110"><path d="${WAVE} V110 H0 Z" fill="${DEEP_SEA}"/><path d="${WAVE}" fill="none" stroke="${SEA_EDGE}" stroke-width="4"/></svg>`,
).toString('base64')}`;

function el(type, style, children) {
  return { type, props: { style: { display: 'flex', ...style }, children } };
}

function card({ title, line, status, mascotUri }) {
  return el(
    'div',
    {
      width: 1200,
      height: 630,
      background: NAVY,
      color: FOAM,
      fontFamily: 'Gabarito',
      padding: 72,
      position: 'relative',
    },
    [
      {
        type: 'img',
        props: {
          src: SEA_URI,
          width: 1200,
          height: 110,
          style: { position: 'absolute', left: 0, top: 520 },
        },
      },
      el(
        'div',
        { flexDirection: 'column', justifyContent: 'space-between', width: 700, height: 440 },
        [
          el(
            'div',
            { alignItems: 'center', fontSize: 28, color: SEA, fontWeight: 700 },
            'A desk companion with a knob',
          ),
          el('div', { flexDirection: 'column' }, [
            el(
              'div',
              {
                fontSize: title.length > 20 ? 68 : title.length > 12 ? 84 : 112,
                fontWeight: 700,
                lineHeight: 1.05,
              },
              title,
            ),
            el('div', { fontSize: 34, color: '#adbdd0', marginTop: 24, lineHeight: 1.25 }, line),
          ]),
          el(
            'div',
            { alignItems: 'center', height: 44 },
            status
              ? [
                  el(
                    'div',
                    {
                      fontSize: 24,
                      color: NAVY,
                      background: SEA,
                      borderRadius: 999,
                      padding: '6px 22px',
                      fontWeight: 700,
                    },
                    status,
                  ),
                ]
              : [],
          ),
        ],
      ),
      {
        type: 'img',
        props: {
          src: mascotUri,
          width: 420,
          height: 420,
          style: { position: 'absolute', left: 736, top: 92 },
        },
      },
    ],
  );
}

async function buildShareImages() {
  await mkdir(`${OUT}/og`, { recursive: true });
  // Gabarito is the brand's lettering; the website serves the same file.
  const data = await readFile(`${WEB_ROOT}app/fonts/gabarito-latin-700.ttf`);
  const fonts = [
    { name: 'Gabarito', data, weight: 700, style: 'normal' },
    { name: 'Gabarito', data, weight: 400, style: 'normal' },
  ];
  const mascotPng = await sharp(`${REPO_ROOT}assets/mascot.svg`, { density: 288 })
    .resize(420, 420)
    .png()
    .toBuffer();
  const mascotUri = `data:image/png;base64,${mascotPng.toString('base64')}`;

  const cards = [
    {
      slug: 'default',
      title: 'A little sea on your desk.',
      line: 'A big knob, three keys and Asa the starfish. No account, no cloud.',
    },
    ...getProducts().map((p) => ({
      slug: p.slug,
      title: p.name,
      line: p.tagline,
      status: PRODUCT_STATUS_LABEL[p.status],
    })),
  ];
  for (const { slug, ...rest } of cards) {
    const svg = await satori(card({ ...rest, mascotUri }), { width: 1200, height: 630, fonts });
    await sharp(Buffer.from(svg)).png().toFile(`${OUT}/og/${slug}.png`);
    console.log(`[assets] og/${slug}.png`);
  }
}

await buildShareImages();
