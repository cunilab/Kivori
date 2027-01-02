import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { solmarin } from '@/content/products/solmarin';
import { getProducts } from '@/content/products';
import ProductsPage from './page';

vi.mock('@/content/products', () => ({ getProducts: vi.fn() }));
vi.mock('@/components/product-card', () => ({ ProductCard: () => null }));
vi.mock('@/components/comparison-table', () => ({ ComparisonTable: () => 'Product comparison' }));

describe('products page', () => {
  it('shows comparison only when there are multiple products', () => {
    vi.mocked(getProducts).mockReturnValue([solmarin]);
    expect(renderToStaticMarkup(createElement(ProductsPage))).not.toContain('Product comparison');

    vi.mocked(getProducts).mockReturnValue([solmarin, { ...solmarin, slug: 'second' }]);
    expect(renderToStaticMarkup(createElement(ProductsPage))).toContain('Product comparison');
  });
});
