import { useEffect, useImperativeHandle, useRef } from 'react';
import type { ReactElement, Ref } from 'react';
import { useMedia } from '@/hooks/use-media';

// One stretch of the water line. It starts and ends flat at the same height, so copies of it join
// without a seam, and a wave that travels one whole stretch ends looking as it began.
const STRETCH = 'c104 0 146 -11 268 -11s170 13 288 13s178 -11 292 -11s115 9 212 9';
const LENGTH = 1060;
const WAVE = 'M-1090 3' + STRETCH.repeat(3);

const DURATION = 1200;
/** Turns closer together than this are one turn of the hand: they get one wave between them. */
const SAME_TURN = 400;

export interface SeaHandle {
  /** One wave across the water, the way the knob turned: 1 is clockwise, -1 the other way. */
  wave: (direction: number) => void;
}

export function SeaDesk({ ref }: { ref?: Ref<SeaHandle> }): ReactElement {
  const water = useRef<SVGGElement>(null);
  const running = useRef<Animation | null>(null);
  const turnedAt = useRef(-Infinity);
  const still = useMedia('(prefers-reduced-motion: reduce)');
  useEffect(() => {
    if (still) running.current?.cancel();
  }, [still]);
  useImperativeHandle(
    ref,
    () => ({
      wave(direction: number) {
        const now = performance.now();
        const since = now - turnedAt.current;
        turnedAt.current = now;
        if (still || since < SAME_TURN || running.current?.playState === 'running') return;
        const way = Math.sign(direction) * LENGTH;
        running.current =
          water.current?.animate?.(
            [
              { transform: 'translateX(0px) scaleY(1)' },
              { transform: `translateX(${way / 2}px) scaleY(2.4)`, offset: 0.5 },
              { transform: `translateX(${way}px) scaleY(1)` },
            ],
            { duration: DURATION, easing: 'ease-in-out' },
          ) ?? null;
      },
    }),
    [still],
  );
  return (
    // A band 48 high holds the line, one unit to the pixel, so the wave is as tall on every desk.
    // The water below is drawn past the band.
    <svg className="desk-sea" viewBox="0 -24 1000 48" preserveAspectRatio="none" aria-hidden="true">
      <g ref={water} className="desk-sea__water">
        <path d={WAVE + 'V2400H-1090Z'} fill="var(--desk-water)" />
        <path
          d={WAVE}
          fill="none"
          stroke="var(--desk-wave)"
          strokeWidth="2"
          vectorEffect="non-scaling-stroke"
        />
      </g>
    </svg>
  );
}
