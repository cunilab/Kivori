import { describe, expect, it } from 'vitest';
import { solmarin } from '@/content/products/solmarin';
import {
  faqJsonLd,
  organizationJsonLd,
  productJsonLd,
  serializeJsonLd,
  softwareApplicationJsonLd,
} from './jsonld';

const origin = new URL('https://solmarin.example');

describe('organizationJsonLd', () => {
  it('names Cunilab with no outside links', () => {
    const org = organizationJsonLd(origin);
    expect(org['@type']).toBe('Organization');
    expect(org.name).toBe('Cunilab');
    expect(org.url).toBe('https://solmarin.example/');
    expect(org).not.toHaveProperty('sameAs');
  });
});

describe('productJsonLd', () => {
  it('describes the product with its brand and share image', () => {
    const data = productJsonLd(solmarin, origin);
    expect(data['@type']).toBe('Product');
    expect(data.name).toBe('Solmarin SLM-CP');
    expect(data.brand).toEqual({ '@type': 'Brand', name: 'Solmarin' });
    expect(data.image).toBe('https://solmarin.example/generated/og/slm-cp.png');
    expect(data.url).toBe('https://solmarin.example/products/slm-cp');
  });

  it('has no offers without a price', () => {
    expect(productJsonLd(solmarin, origin)).not.toHaveProperty('offers');
    expect(
      productJsonLd({ ...solmarin, buyUrl: 'https://buy.example' }, origin),
    ).not.toHaveProperty('offers');
  });

  it('adds an offer once there is a price', () => {
    const data = productJsonLd({ ...solmarin, price: '$99' }, origin);
    expect(data.offers).toMatchObject({ '@type': 'Offer', price: '$99' });
  });
});

describe('faqJsonLd', () => {
  it('maps each item to a Question with an accepted Answer', () => {
    const data = faqJsonLd([{ question: 'Q?', answer: 'A.' }]);
    expect(data['@type']).toBe('FAQPage');
    expect(data.mainEntity).toEqual([
      { '@type': 'Question', name: 'Q?', acceptedAnswer: { '@type': 'Answer', text: 'A.' } },
    ]);
  });
});

describe('serializeJsonLd', () => {
  it('escapes < so the script tag cannot be closed from content', () => {
    const out = serializeJsonLd({ text: '</script><b>' });
    expect(out).not.toContain('<');
    expect(JSON.parse(out).text).toBe('</script><b>');
  });
});

describe('softwareApplicationJsonLd', () => {
  it('describes the desktop platforms with its version and no offers', () => {
    const data = softwareApplicationJsonLd('0.1.0', origin);
    expect(data['@type']).toBe('SoftwareApplication');
    expect(data.name).toBe('Solmarin');
    expect(data.operatingSystem).toBe('Windows 10, Windows 11');
    expect(data.applicationCategory).toBe('UtilitiesApplication');
    expect(data.softwareVersion).toBe('0.1.0');
    expect(data.url).toBe('https://solmarin.example/download');
    expect(data).not.toHaveProperty('offers');
  });

  it('includes macOS only when a Mac artifact is available', () => {
    expect(softwareApplicationJsonLd('0.2.1', origin, true).operatingSystem).toBe(
      'Windows 10, Windows 11, macOS (Apple Silicon)',
    );
  });

  it('omits the version when no release is known', () => {
    expect(softwareApplicationJsonLd(undefined, origin)).not.toHaveProperty('softwareVersion');
  });
});
