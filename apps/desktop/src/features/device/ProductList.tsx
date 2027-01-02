import type { ReactElement } from 'react';
import type { ProductPresentationDto } from '@/lib/ipc/types';

/** The supported products and how to tell which one is in the hand. */
export function ProductList({
  products,
}: {
  products: readonly ProductPresentationDto[];
}): ReactElement | null {
  if (!products.length) return null;
  return (
    <ul className="products field">
      {products.map((product) => (
        <li key={product.model}>
          <b>{product.displayName}</b>
          {product.recognitionHint ? (
            <span className="small">{product.recognitionHint}</span>
          ) : null}
        </li>
      ))}
    </ul>
  );
}
