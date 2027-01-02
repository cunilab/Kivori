import { initOpenNextCloudflareForDev } from '@opennextjs/cloudflare';
import type { NextConfig } from 'next';
import { fileURLToPath } from 'node:url';
import { OLD_PRODUCT_REDIRECTS } from './lib/legacy-names';

// The repo root: brand art lives in <root>/assets and is imported through `@brand` (never copied).
const REPO_ROOT = fileURLToPath(new URL('../..', import.meta.url));

const nextConfig: NextConfig = {
  // Let the bundler and the file tracer read the shared brand assets outside apps/web.
  turbopack: {
    root: REPO_ROOT,
    // Curated release notes (content/releases/*.md) are imported as plain text.
    rules: { '*.md': { loaders: ['./scripts/md-loader.cjs'], as: '*.js' } },
  },
  outputFileTracingRoot: REPO_ROOT,
  // @solmarin/ui ships TypeScript source (no build step); Next compiles it with the app.
  transpilePackages: ['@solmarin/ui'],
  // Images are pre-sized in the repo; Cloudflare image resizing is a paid add-on.
  images: { unoptimized: true },
  // Version history now lives on the download page.
  redirects: async () => [
    ...OLD_PRODUCT_REDIRECTS,
    { source: '/changelog', destination: '/download#history', permanent: true },
  ],
};

initOpenNextCloudflareForDev();

export default nextConfig;
