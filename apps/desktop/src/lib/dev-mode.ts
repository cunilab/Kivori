import { storedSwitch } from './stored-switch';

// Developer tools: a per-computer preference, off by default. Device Studio also requires its
// build gate.
const devMode = storedSwitch('solmarin.developerMode');

export const setDevMode = devMode.set;
export const useDevMode = devMode.use;
