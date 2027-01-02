import { faceExamples } from '@/features/usage-display/face-examples';
import agents from '@/features/usage-display/demo/agents.png';
import focus from '@/features/usage-display/demo/focus.png';
import load from '@/features/usage-display/demo/load.png';
import music from '@/features/usage-display/demo/music.png';
import { mockPicture } from './mock-screens';
import productArt from '../../../../../products/bobber/recognition.png';
import type { UsageScreenFrame } from './index';
import {
  BOBBER_CLOCK_FACES as CLOCK_FACES,
  BOBBER_DISPLAYS as DISPLAYS,
  BOBBER_USAGE_FACES as USAGE_FACES,
  PREVIEW_DIM,
  type BobberDisplay as Display,
  type BobberSettingsDto as Settings,
  type ConnectionStatusDto,
  type ProductPresentationDto,
} from './types';

export const simulatedGeneration = 1;
const product = 'bobber';
export const simulationPresentation: ProductPresentationDto = {
  displayName: 'Solmarin Bobber',
  model: 'SLM-BR',
  art: product,
  controlLayout: null,
  desktopFeatures: ['usage-displays', 'ai-accounts', 'touch'],
  recognitionHint: 'Round screen with a touch sensor',
};

export function simulatedArt(key: string): string | null {
  return key === product ? productArt : null;
}

export function simulatedConnection(base: ConnectionStatusDto): ConnectionStatusDto {
  return {
    ...base,
    connection: 'connected',
    connectionGeneration: simulatedGeneration,
    capabilities: ['productIdentityV1', 'bobberLinkV1', 'bobberDisplaysV1', 'usageScreenV1'],
    device: {
      presentation: simulationPresentation,
      firmwareVersion: '0.1.1',
      protocolVersion: { major: 0, minor: 8 },
      deviceIdHashShort: '3e713381',
      identity: {
        product: simulationPresentation.displayName,
        board: 'RP2040-Zero',
        hwRev: null,
        source: 'build',
        known: true,
      },
    },
  };
}

const examples = { agents, focus, load, music };
/** The face with the sample accounts on it; a face that names none is the ordinary example. */
const liveFace = (face: keyof typeof faceExamples): string =>
  mockPicture(`live-${face.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)}`) ??
  faceExamples[face];
const pixelsByUrl = new Map<string, Promise<Uint8ClampedArray | null>>();
let selected: Display | null = null;
let taps = 0;

function enabledDisplays(settings: Settings): Display[] {
  return settings.order.filter((display) => settings.enabled[DISPLAYS.indexOf(display)]);
}

export function mockTapUsageDisplay(settings: Settings): void {
  const enabled = enabledDisplays(settings);
  const current = selected === null ? 0 : enabled.indexOf(selected);
  selected = enabled[(current + 1) % enabled.length] ?? null;
  taps++;
}

async function examplePixels(url: string): Promise<Uint8ClampedArray | null> {
  const cached = pixelsByUrl.get(url);
  if (cached) return cached;
  const task = (async () => {
    const image = new Image();
    image.src = url;
    await image.decode();
    const canvas = document.createElement('canvas');
    canvas.width = PREVIEW_DIM;
    canvas.height = PREVIEW_DIM;
    const context = canvas.getContext('2d');
    if (!context) return null;
    context.drawImage(image, 0, 0, PREVIEW_DIM, PREVIEW_DIM);
    return context.getImageData(0, 0, PREVIEW_DIM, PREVIEW_DIM).data;
  })();
  pixelsByUrl.set(url, task);
  return task;
}

export async function mockUsageScreen(
  settings: Settings,
  generation: number,
  includePixels: boolean,
): Promise<UsageScreenFrame | null> {
  if (generation !== simulatedGeneration) return null;
  const enabled = enabledDisplays(settings);
  const display = selected && enabled.includes(selected) ? selected : enabled[0];
  if (!display) return null;
  const [face, url] =
    display === 'usage'
      ? [USAGE_FACES.indexOf(settings.usageFace), liveFace(settings.usageFace)]
      : display === 'clock'
        ? [6 + CLOCK_FACES.indexOf(settings.clockFace), liveFace(settings.clockFace)]
        : [7 + DISPLAYS.indexOf(display), examples[display]];
  return { taps, face, layer: 0, pixels: includePixels ? await examplePixels(url) : null };
}
