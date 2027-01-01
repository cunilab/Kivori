const preview = 'usage-display';

export function usageSimulationEnabled(): boolean {
  return (
    import.meta.env.DEV &&
    typeof location !== 'undefined' &&
    new URLSearchParams(location.search).get('preview') === preview
  );
}

/** Reloads so simulated controls and requests have their own webview state. */
export function setUsageSimulation(enabled: boolean): void {
  if (!import.meta.env.DEV) return;
  const url = new URL(location.href);
  if (enabled) url.searchParams.set('preview', preview);
  else url.searchParams.delete('preview');
  location.assign(url);
}
