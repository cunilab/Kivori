import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import './index.css';
import { brandIconUrl } from './lib/brand';
import { renewStorageKeys } from './lib/legacy-names';
import { applyTheme } from './lib/theme';

// Set from the bundled asset URL so the tab icon also works under `vite dev` (a static href that
// points outside the app folder is not served there).
document.getElementById('favicon')?.setAttribute('href', brandIconUrl);

renewStorageKeys();
applyTheme();

// This is an app window, not a web page: the webview's reload keys would throw away what is on it.
if (import.meta.env.PROD) {
  window.addEventListener('keydown', (event) => {
    const reload = (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'r';
    if (reload || event.key === 'F5') event.preventDefault();
  });
}

const container = document.getElementById('root');
if (container) {
  createRoot(container).render(
    <StrictMode>
      <App />
    </StrictMode>,
  );
}
