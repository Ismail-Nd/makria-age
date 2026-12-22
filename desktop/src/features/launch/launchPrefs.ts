import { loadSoundsEnabled } from "../settings/model/sounds";
import { readFlag, writeFlag } from "../settings/model/storageFlags";

const ANIMATION_KEY = "age.launchAnimation";
const SOUND_KEY = "age.launchSound";
/** Survives a webview reload but not a restart, so the intro plays once per launch. */
const PLAYED_KEY = "age.launchPlayed";

export const loadLaunchAnimation = () => readFlag(ANIMATION_KEY) ?? true;
export const saveLaunchAnimation = (on: boolean) =>
  writeFlag(ANIMATION_KEY, on);

export const loadLaunchSound = () => readFlag(SOUND_KEY) ?? true;
export const saveLaunchSound = (on: boolean) => writeFlag(SOUND_KEY, on);

/** The app-wide Sounds switch silences the launch as well. */
export const launchSoundAudible = () =>
  loadSoundsEnabled() && loadLaunchSound();

/** True once per launch, when the intro is wanted. index.html paints the same decision first. */
export function claimLaunchIntro(): boolean {
  if (!loadLaunchAnimation()) return false;
  if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches)
    return false;
  try {
    if (sessionStorage.getItem(PLAYED_KEY)) return false;
    sessionStorage.setItem(PLAYED_KEY, "1");
  } catch {
    return false;
  }
  return true;
}
