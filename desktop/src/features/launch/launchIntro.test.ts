// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const sound = vi.hoisted(() => ({
  ready: Promise.resolve(true),
  begin: vi.fn(),
  setMuted: vi.fn(),
  stop: vi.fn(),
}));
const createLaunchSound = vi.hoisted(() => vi.fn());
vi.mock("./launchSound", () => ({ createLaunchSound }));

import { LAUNCH, playLaunchIntro } from "./launchIntro";
import {
  claimLaunchIntro,
  loadLaunchSound,
  saveLaunchAnimation,
  saveLaunchSound,
} from "./launchPrefs";
import { saveSoundsEnabled } from "../settings/model/sounds";

const reveal = vi.fn();
const done = vi.fn();
let splash: HTMLElement;

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  localStorage.clear();
  sessionStorage.clear();
  createLaunchSound.mockReturnValue(sound);
  document.body.innerHTML = '<div id="boot-splash" aria-hidden="true"></div>';
  splash = document.getElementById("boot-splash")!;
});
afterEach(() => {
  vi.advanceTimersByTime(10_000);
  vi.useRealTimers();
});

const start = async () => {
  void playLaunchIntro(splash, { reveal, done });
  await vi.advanceTimersByTimeAsync(0);
};
const press = (key: string, init = {}) => {
  const event = new KeyboardEvent("keydown", {
    key,
    bubbles: true,
    cancelable: true,
    ...init,
  });
  window.dispatchEvent(event);
  return event;
};
const mute = () => splash.querySelector<HTMLButtonElement>(".launch-mute")!;

it("plays to the end, revealing the app before it leaves", async () => {
  await start();
  expect(createLaunchSound).toHaveBeenCalledWith(false);
  expect(sound.begin).toHaveBeenCalledOnce();
  vi.advanceTimersByTime(LAUNCH.flight);
  expect(reveal).toHaveBeenCalledOnce();
  expect(done).not.toHaveBeenCalled();
  vi.advanceTimersByTime(LAUNCH.end - LAUNCH.flight);
  expect(done).toHaveBeenCalledOnce();
  // Keys belong to the app again.
  expect(press("a").defaultPrevented).toBe(false);
});

it("skips once on any key, but leaves shortcuts to the app", async () => {
  await start();
  expect(press("q", { ctrlKey: true }).defaultPrevented).toBe(false);
  expect(done).not.toHaveBeenCalled();
  expect(press("Escape").defaultPrevented).toBe(true);
  expect(sound.stop).toHaveBeenCalledOnce();
  vi.advanceTimersByTime(LAUNCH.end);
  expect(reveal).toHaveBeenCalledOnce();
  expect(done).toHaveBeenCalledOnce();
});

it("skips on a click", async () => {
  await start();
  splash.click();
  expect(done).toHaveBeenCalledOnce();
});

it("mutes with M or the button, without skipping, and remembers it", async () => {
  await start();
  press("m");
  expect(sound.setMuted).toHaveBeenLastCalledWith(true);
  expect(loadLaunchSound()).toBe(false);
  expect(mute().getAttribute("aria-pressed")).toBe("true");
  mute().click();
  expect(sound.setMuted).toHaveBeenLastCalledWith(false);
  expect(loadLaunchSound()).toBe(true);
  expect(done).not.toHaveBeenCalled();
});

it("starts silent when the launch sound was muted", async () => {
  saveLaunchSound(false);
  await start();
  expect(createLaunchSound).toHaveBeenCalledWith(true);
});

it("stays silent, and never turns Sounds back on, when all sounds are off", async () => {
  saveSoundsEnabled(false);
  await start();
  expect(createLaunchSound).toHaveBeenCalledWith(true);
  expect(mute().hidden).toBe(true);
  press("m");
  expect(sound.setMuted).not.toHaveBeenCalled();
  expect(localStorage.getItem("monocode.sounds")).toBe("0");
});

it("still plays when audio is unavailable", async () => {
  createLaunchSound.mockReturnValue(null);
  await start();
  vi.advanceTimersByTime(LAUNCH.end);
  expect(done).toHaveBeenCalledOnce();
});

it("claims the intro once per launch, and never when turned off", () => {
  saveLaunchAnimation(false);
  expect(claimLaunchIntro()).toBe(false);
  saveLaunchAnimation(true);
  expect(claimLaunchIntro()).toBe(true);
  expect(claimLaunchIntro()).toBe(false);
});
