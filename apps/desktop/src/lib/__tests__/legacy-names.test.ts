import { beforeEach, expect, it } from 'vitest';
import { renewStorageKeys } from '../legacy-names';

beforeEach(() => localStorage.clear());

it('gives stored choices their new names and keeps newer ones', () => {
  localStorage.setItem('kivori.theme', 'dark');
  localStorage.setItem('kivori.developerMode', 'true');
  localStorage.setItem('kivori.device-setup.KV-B1', 'true');
  localStorage.setItem('kivori.mascot.personality', 'calm');
  localStorage.setItem('solmarin.developerMode', 'false');
  localStorage.setItem('other', 'kept');

  renewStorageKeys();
  renewStorageKeys();

  expect({ ...localStorage }).toEqual({
    'solmarin.theme': 'dark',
    'solmarin.developerMode': 'false',
    'solmarin.device-setup.SLM-BR': 'true',
    'solmarin.mascot.personality': 'calm',
    other: 'kept',
  });
});
