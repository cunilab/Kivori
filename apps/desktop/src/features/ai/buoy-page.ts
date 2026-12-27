import { storedSwitch } from '@/lib/stored-switch';

// Whether Buoy has its own page in the row on top. Off until it is opened from Settings, so nobody
// without one sees it, and nothing is looked for before.
const buoyPage = storedSwitch('kivori.buoyPage');

export const setBuoyPage = buoyPage.set;
export const useBuoyPage = buoyPage.use;
