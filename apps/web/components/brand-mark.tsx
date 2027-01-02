import type { ReactElement } from 'react';
import logoOnLight from '@brand/logo/solmarin-on-light.svg';
import logoOnNavy from '@brand/logo/solmarin-on-navy.svg';

/** The Solmarin logo: Asa beside the name. Navy letters by day, white ones by night. */
export function BrandLogo(): ReactElement {
  // The brand files are 513 x 98; 162 px keeps the logo above its 160 px minimum.
  const size = { width: 162, height: 31 };
  return (
    <>
      <img {...size} src={logoOnLight.src} alt="Solmarin" className="dark:hidden" />
      <img {...size} src={logoOnNavy.src} alt="Solmarin" className="hidden dark:block" />
    </>
  );
}
