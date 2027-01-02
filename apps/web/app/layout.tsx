import type { Metadata, Viewport } from 'next';
import localFont from 'next/font/local';
import type { ReactElement, ReactNode } from 'react';
import { ThemeProvider } from 'next-themes';
import brandIcon from '@brand/icon/solmarin-icon.svg';
import { SiteFooter } from '@/components/site-footer';
import { JsonLd } from '@/components/json-ld';
import { SiteHeader } from '@/components/site-header';
import { organizationJsonLd } from '@/lib/jsonld';
import { DESCRIPTION, ogImagePath, resolveSiteUrl, SITE_NAME } from '@/lib/site';
import './globals.css';

export const metadata: Metadata = {
  metadataBase: resolveSiteUrl(process.env.SITE_URL),
  title: { default: SITE_NAME, template: `%s · ${SITE_NAME}` },
  description: DESCRIPTION,
  // The favicon is the brand SVG itself, imported through @brand (hashed into /_next/static; never copied).
  // An `app/icon.tsx` ImageResponse was tried and dropped: its static prerender is not served by the
  // Worker without an incremental cache (arrives in W3), and it adds the resvg wasm to the bundle.
  icons: { icon: { url: brandIcon.src, type: 'image/svg+xml' } },
  // Pages without their own share image fall back to the build-time default (scripts/build-assets.mjs).
  openGraph: {
    siteName: SITE_NAME,
    type: 'website',
    images: [{ url: ogImagePath(), width: 1200, height: 630, alt: SITE_NAME }],
  },
  twitter: { card: 'summary_large_image', images: [ogImagePath()] },
};

// Self-hosted fonts keep the site and the device preview independent of third-party requests.
const body = localFont({
  src: './fonts/instrument-sans-latin-wght.woff2',
  weight: '400 600',
  variable: '--font-instrument',
  display: 'swap',
  adjustFontFallback: 'Arial',
});
// The brand letters, for headings and the product names.
const display = localFont({
  src: './fonts/gabarito-latin-700.ttf',
  weight: '400 900',
  variable: '--font-gabarito',
  display: 'swap',
  adjustFontFallback: 'Arial',
});
const pixel = localFont({
  src: [
    { path: './fonts/silkscreen-latin-400.woff2', weight: '400', style: 'normal' },
    { path: './fonts/silkscreen-latin-700.woff2', weight: '700', style: 'normal' },
  ],
  variable: '--font-silkscreen',
  display: 'swap',
  adjustFontFallback: 'Arial',
});

export const viewport: Viewport = {
  themeColor: [
    { media: '(prefers-color-scheme: light)', color: '#f9f7f2' },
    { media: '(prefers-color-scheme: dark)', color: '#0b1220' },
  ],
};

export default function RootLayout({ children }: { children: ReactNode }): ReactElement {
  return (
    <html
      lang="en"
      className={`${body.variable} ${display.variable} ${pixel.variable}`}
      suppressHydrationWarning
    >
      <body className="flex min-h-screen flex-col">
        <ThemeProvider
          attribute="class"
          defaultTheme="system"
          enableSystem
          disableTransitionOnChange
        >
          <a
            href="#main"
            className="sr-only focus:not-sr-only focus:fixed focus:top-3 focus:left-3 focus:z-[60] focus:rounded-full focus:bg-primary focus:px-4 focus:py-2 focus:text-primary-foreground"
          >
            Skip to content
          </a>
          <SiteHeader />
          <main id="main" className="flex-1">
            {children}
          </main>
          <SiteFooter />
          <JsonLd data={organizationJsonLd()} />
        </ThemeProvider>
      </body>
    </html>
  );
}
