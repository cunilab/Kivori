import { storedSwitch } from '@/lib/stored-switch';

// Whether Bobber has its own page in the row on top. Off until it is opened from Settings, so nobody
// without one sees it, and nothing is looked for before.
const bobberPage = storedSwitch('solmarin.bobberPage');

export const setBobberPage = bobberPage.set;
export const useBobberPage = bobberPage.use;
