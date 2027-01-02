import { describe, expect, it } from 'vitest';
import { solmarin } from '@/content/products/solmarin';
import type { Product } from '@/content/products/types';
import { buildComparison } from './comparison';

const other: Product = {
  ...solmarin,
  slug: 'solmarin-mini',
  name: 'Solmarin Mini',
  price: '$99',
  specs: [
    { group: 'Display', rows: [{ label: 'Display', value: 'Smaller colour screen' }] },
    { group: 'Extras', rows: [{ label: 'Stand', value: 'Yes' }] },
  ],
};

describe('buildComparison', () => {
  it('renders a single product cleanly', () => {
    const c = buildComparison([solmarin]);
    expect(c.columns).toEqual([{ slug: 'slm-cp', name: 'Solmarin SLM-CP', edition: 'Beta' }]);
    expect(c.groups[0]).toEqual({
      group: 'Overview',
      rows: [
        { label: 'Status', values: ['Coming soon'] },
        { label: 'Price', values: ['Coming soon'] },
      ],
    });
    const display = c.groups.find((g) => g.group === 'Display');
    expect(display?.rows[0]).toEqual({ label: 'Display', values: ['Bright colour screen'] });
    for (const g of c.groups) for (const r of g.rows) expect(r.values).toHaveLength(1);
  });

  it('lines shared rows up and leaves gaps for rows only one product has', () => {
    const c = buildComparison([solmarin, other]);
    const display = c.groups.find((g) => g.group === 'Display');
    expect(display?.rows.find((r) => r.label === 'Display')?.values).toEqual([
      'Bright colour screen',
      'Smaller colour screen',
    ]);
    expect(display?.rows.find((r) => r.label === 'Views')?.values[1]).toBeNull();
    expect(c.groups.find((g) => g.group === 'Extras')?.rows[0].values).toEqual([null, 'Yes']);
    expect(c.groups[0].rows[1].values).toEqual(['Coming soon', '$99']);
  });

  it('handles an empty lineup', () => {
    expect(buildComparison([]).columns).toEqual([]);
  });
});
