import { renders } from '@/lib/media';
import { catalogProduct } from './catalog';
import type { Product } from './types';

const device = catalogProduct('capstan');

// Public selling points only. Keep part names, exact dimensions and build details out of this file;
// a fact that is not decided yet is left out rather than guessed.
export const solmarin: Product = {
  id: device.id,
  model: device.model,
  slug: device.model.toLowerCase(),
  name: `Solmarin ${device.model}`,
  edition: 'Beta',
  status: 'coming-soon',
  tagline: 'Control the desktop physically. Understand the desktop visually.',
  summary:
    'A desk companion you control your computer with: a physical knob and three buttons, and a small screen where Asa shows what Solmarin knows.',
  hero: {
    art: device.image ? 'catalog-image' : 'rotary-three-button',
    alt: `Illustration of ${device.model}: a big knob on the left, a square screen and three buttons on the right.`,
    image: { ...(device.image ?? renders.heroTransparent), alt: `Solmarin ${device.model}` },
  },
  features: [
    {
      title: 'App-aware profiles',
      body: 'The controls change to suit the app in front of you: media keys in a player, tab switching in a browser. Built in: General, Browser, Code, Media, Zoom and Teams. Hold the middle button to pin one.',
      icon: 'layers',
    },
    {
      title: 'Honest confirmations',
      body: 'The screen can show Confirmed, Started, Unverified or Error. Shortcuts and media keys show a short key pulse because Solmarin cannot confirm their effect.',
      icon: 'shield-check',
    },
    {
      title: 'Macros',
      body: 'A macro runs up to 8 steps in order, with optional waits. It stops at the first step that fails and reports its least-confirmed step.',
      icon: 'list',
    },
    {
      title: 'Display views',
      body: 'The screen is home to Asa, with the profile, clock and control labels around it. Switch between Asa, Clock, Volume, Media and System (CPU and memory) with a double press.',
      icon: 'monitor',
    },
    {
      title: 'Asa reactions',
      body: 'Asa looks strained under heavy load, muted when you are muted and happy after a confirmed action. Turn reactions on or off and set their intensity to Low, Normal or High.',
      icon: 'smile',
    },
    {
      title: 'Restart and recovery',
      body: 'Hold the knob for about 10 seconds to restart Solmarin even if the app is closed. If an update fails or the device will not connect, choose Restore with the BOOT button on the Device page. The app guides you through it.',
      icon: 'life-bobber',
    },
    {
      title: 'Offline by design',
      body: 'No account, no cloud and no telemetry. Controls and the screen work offline, and your settings stay on your computer. On Windows, the app checks GitHub for updates at startup and daily. You can turn this off. Mac updates are manual.',
      icon: 'wifi-off',
    },
  ],
  specs: [
    {
      group: 'Controls',
      rows: [
        { label: 'Controls', value: 'Clicky knob with press, plus three buttons' },
        { label: 'Buttons', value: 'Press and Hold on each button' },
        { label: 'Restart', value: 'Hold the knob for about 10 seconds' },
      ],
    },
    {
      group: 'Display',
      rows: [
        { label: 'Display', value: 'Bright colour screen' },
        { label: 'Views', value: 'Asa, Clock, Volume, Media, System' },
      ],
    },
    {
      group: 'Connection',
      rows: [{ label: 'Connection', value: 'USB-C (power and data)' }],
    },
    {
      group: 'Design',
      rows: [
        { label: 'Size', value: 'Fits beside your keyboard' },
        { label: 'Angle', value: 'Tilted towards you' },
      ],
    },
    {
      group: 'Software',
      rows: [
        { label: 'Desktop app', value: 'Solmarin Desktop' },
        {
          label: 'Works with',
          value:
            'Windows 10 and 11 beta · Apple Silicon Mac beta in validation · Linux not available yet',
        },
        { label: 'Privacy', value: 'Works offline, no account, no telemetry' },
      ],
    },
  ],
  compatibility: [
    { os: 'Windows', status: 'supported-beta' },
    { os: 'macOS (Apple Silicon)', status: 'beta-pending' },
    { os: 'Linux', status: 'later' },
  ],
  faq: [
    {
      question: 'Does Solmarin need an account or the internet?',
      answer:
        'Controls and the screen work offline without an account. Your settings and Activity stay on your computer. On Windows, optional app update checks contact GitHub. On Mac, app updates are manual.',
    },
    {
      question: 'Which computers does it work with?',
      answer:
        'The beta supports Windows 10 and 11. Apple Silicon Macs are in beta validation. On Mac, you install updates by hand and per-app volume is unavailable. Linux is not available yet.',
    },
    {
      question: 'How does it connect?',
      answer:
        'With a USB-C data cable, which also powers it. Solmarin finds the device by itself, so there is no port to choose. Some USB-C cables only carry power; use a data cable.',
    },
    {
      question: 'How do I know an action really worked?',
      answer:
        'Green is Confirmed, blue is Started, amber is Unverified and red is Error. Shortcuts and media keys show a short key pulse because Solmarin cannot confirm their effect.',
    },
    {
      question: 'What if the app crashes or an update fails?',
      answer:
        'If the app stops, the screen shows Offline within about 4 seconds. Holding the knob for about 10 seconds restarts the device without the app. If an update fails or the device will not connect, choose Restore with the BOOT button on the Device page. The app shows when to hold BOOT while plugging the device back in.',
    },
    {
      question: 'How much is it and when does it ship?',
      answer:
        'There is no price or ship date yet. Join the waitlist and we will tell you when there is.',
    },
  ],
};
