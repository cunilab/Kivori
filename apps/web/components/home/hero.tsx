import Link from 'next/link';
import type { ReactElement } from 'react';
import { ProductShot } from '@/components/product-shot';
import { renders } from '@/lib/media';

export function Hero(): ReactElement {
  return (
    <section data-home aria-labelledby="hero-title" className="overflow-x-clip">
      <div className="mx-auto max-w-[calc(1180px+4rem)] px-5 pt-12 text-center sm:px-8 sm:pt-16">
        <h1
          id="hero-title"
          className="home-display mx-auto text-[clamp(2.6rem,6.6vw,5.25rem)] text-home-ink"
        >
          <span className="block">One knob. Three keys.</span>
          <span className="block">A little sea on your desk.</span>
        </h1>
        <p className="mx-auto mt-6 max-w-[44ch] text-lg text-home-graphite sm:text-xl">
          SLM-CP sits beside your keyboard. Turn, press and glance to control your computer, and the
          little screen shows what Solmarin knows.
        </p>
        <div className="mt-8 flex flex-wrap items-center justify-center gap-3">
          <Link
            href="/#waitlist"
            className="inline-flex h-12 items-center rounded-full bg-sea px-7 font-semibold text-[#0b1220] transition-transform active:scale-[0.97]"
          >
            Join the waitlist
          </Link>
          <Link
            href="#try"
            className="inline-flex h-12 items-center rounded-full px-6 font-semibold text-home-ink ring-1 ring-home-hairline transition-colors ring-inset hover:bg-home-raised"
          >
            Try it live
          </Link>
        </div>
        <p className="mt-5 text-sm text-home-graphite">
          In development. No price or ship date yet.
        </p>
      </div>
      {/* The product floats on the brand's sea: one wave line, water below it. */}
      <div className="relative -mt-[6%] lg:-mt-36">
        <div aria-hidden="true" className="absolute inset-x-0 bottom-0 h-[42%]">
          <svg
            viewBox="0 0 1440 40"
            preserveAspectRatio="none"
            className="block h-6 w-full fill-water stroke-water-edge sm:h-10"
          >
            <path
              d="M0 22 Q120 6 240 22 T480 22 T720 22 T960 22 T1200 22 T1440 22 V40 H0 Z"
              stroke="none"
            />
            <path
              d="M0 22 Q120 6 240 22 T480 22 T720 22 T960 22 T1200 22 T1440 22"
              fill="none"
              strokeWidth="3"
              vectorEffect="non-scaling-stroke"
            />
          </svg>
          <div className="h-[calc(100%-1.5rem)] bg-water sm:h-[calc(100%-2.5rem)]" />
        </div>
        <div className="home-rise relative left-1/2 w-[min(1040px,118vw)] max-w-none -translate-x-1/2">
          <ProductShot
            image={renders.heroCutout}
            large
            priority
            sizes="(min-width: 1120px) 1120px, 118vw"
          />
        </div>
      </div>
    </section>
  );
}
