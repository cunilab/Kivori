import Link from 'next/link';
import type { ReactElement } from 'react';
import { BrandLogo } from '@/components/brand-mark';
import { SiteNav } from '@/components/site-nav';

export function SiteHeader(): ReactElement {
  return (
    <header className="sticky top-0 z-50 border-b border-border bg-background/95 backdrop-blur">
      <div className="mx-auto flex h-16 max-w-[calc(1180px+4rem)] items-center justify-between gap-4 px-5 sm:px-8">
        <Link href="/" className="flex w-fit items-center">
          <BrandLogo />
        </Link>
        <SiteNav />
      </div>
    </header>
  );
}
