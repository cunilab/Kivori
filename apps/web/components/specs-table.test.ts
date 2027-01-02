import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { solmarin } from '@/content/products/solmarin';
import { SpecsTable } from './specs-table';

describe('product specifications', () => {
  it('renders every group, label and value from the product', () => {
    const html = renderToStaticMarkup(
      createElement(SpecsTable, { groups: solmarin.specs, name: solmarin.name }),
    );
    expect(html).toContain(`${solmarin.name} tech specs`);
    for (const group of solmarin.specs) {
      expect(html).toContain(group.group);
      for (const row of group.rows) {
        expect(html).toContain(row.label);
        expect(html).toContain(row.value);
      }
    }
  });
});
