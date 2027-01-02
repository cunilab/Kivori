// What the webview stored under the app's earlier names. The Rust side copies the storage folder
// into the new app data folder (`config/legacy_names.rs`); this gives the keys their new names.

const MODELS: [string, string][] = [
  ['KV-B1', 'SLM-BR'],
  ['KV-P1', 'SLM-CP'],
];

export function renewStorageKeys(): void {
  try {
    const old = Object.keys(localStorage).filter((key) => key.startsWith('kivori.'));
    for (const key of old) {
      const renamed = MODELS.reduce(
        (next, [from, to]) => next.replace(from, to),
        key.replace(/^kivori\./, 'solmarin.'),
      );
      const value = localStorage.getItem(key);
      // A choice already made under the new name wins.
      if (value !== null && localStorage.getItem(renamed) === null) {
        localStorage.setItem(renamed, value);
      }
      localStorage.removeItem(key);
    }
  } catch {
    // Storage can be unavailable; the defaults then apply.
  }
}
