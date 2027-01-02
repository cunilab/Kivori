import { describe, expect, it } from 'vitest';
import { DEFAULT_SITE_URL, requireProductionSiteUrl, resolveSiteUrl } from './site';

describe('resolveSiteUrl', () => {
  it('falls back to the dev origin when unset or blank', () => {
    expect(resolveSiteUrl(undefined).href).toBe(`${DEFAULT_SITE_URL}/`);
    expect(resolveSiteUrl('   ').href).toBe(`${DEFAULT_SITE_URL}/`);
  });

  it('accepts an absolute https origin and drops any path', () => {
    expect(resolveSiteUrl('https://solmarin.example/some/path').href).toBe(
      'https://solmarin.example/',
    );
  });

  it('rejects malformed or non-http values', () => {
    expect(resolveSiteUrl('not a url').href).toBe(`${DEFAULT_SITE_URL}/`);
    expect(resolveSiteUrl('ftp://solmarin.example').href).toBe(`${DEFAULT_SITE_URL}/`);
  });
});

describe('requireProductionSiteUrl', () => {
  it('returns the origin for a public URL and drops any path', () => {
    expect(requireProductionSiteUrl('https://kivori-web.andres12holivin.workers.dev/')).toBe(
      'https://kivori-web.andres12holivin.workers.dev',
    );
    expect(requireProductionSiteUrl('https://solmarin.example/some/path')).toBe(
      'https://solmarin.example',
    );
  });

  it('rejects missing, blank, invalid, or non-http values', () => {
    expect(() => requireProductionSiteUrl(undefined)).toThrow('SITE_URL must be set');
    expect(() => requireProductionSiteUrl('   ')).toThrow('SITE_URL must be set');
    expect(() => requireProductionSiteUrl('not a url')).toThrow('not a valid URL');
    expect(() => requireProductionSiteUrl('ftp://solmarin.example')).toThrow('http:// or https://');
  });

  it('rejects localhost and loopback addresses', () => {
    for (const value of [
      'http://localhost:3000',
      'https://localhost',
      'https://app.localhost',
      'http://127.0.0.1:3000',
      'http://[::1]:3000',
      'http://0.0.0.0:3000',
    ]) {
      expect(() => requireProductionSiteUrl(value)).toThrow('must not point to localhost');
    }
  });
});
