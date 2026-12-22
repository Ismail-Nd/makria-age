import "./launch.css";
import { MARK_PATHS } from "./mark";
import { createLaunchSound } from "./launchSound";
import { launchSoundAudible, saveLaunchSound } from "./launchPrefs";
import { loadSoundsEnabled } from "../settings/model/sounds";

/** Milliseconds from the start. launch.css and launchSound.ts follow the same beats. */
export const LAUNCH = { flight: 2450, landing: 2950, end: 3200 };

const SPEAKER =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M7.5 3 4.6 5.4H2.5v5.2h2.1L7.5 13z"/><path class="launch-waves" d="M10 5.8a3 3 0 0 1 0 4.4M12 4a5.6 5.6 0 0 1 0 8"/><path class="launch-cross" d="m10.2 6.2 3.6 3.6m0-3.6-3.6 3.6"/></svg>';

function markup() {
  const strokes = MARK_PATHS.map((d) => `<path pathLength="1" d="${d}"/>`).join(
    "",
  );
  return `
<div class="launch-stage" aria-hidden="true">
  <i class="launch-glow"></i><i class="launch-ring"></i><i class="launch-ring"></i>
  <div class="launch-mark">
    <svg viewBox="0 0 128 128"><g class="launch-strokes">${strokes}</g><path class="launch-fill" fill-rule="evenodd" d="${MARK_PATHS.join("")}"/></svg>
    <img src="/age.svg" alt="">
  </div>
  <div class="launch-words"><span class="launch-studio">MAKRIA LABS</span><span class="launch-name">AGE</span></div>
  <i class="launch-flash"></i>
</div>
<div class="launch-controls">
  <button type="button" class="launch-mute">${SPEAKER}<span></span></button>
  <span aria-hidden="true">Press any key to skip</span>
</div>`;
}

/**
 * Play the intro inside the boot splash, over an app that has already painted.
 * `reveal` runs once, when the app underneath should show; `done` when the splash can go.
 */
export async function playLaunchIntro(
  splash: HTMLElement,
  { reveal, done }: { reveal: () => void; done: () => void },
) {
  splash.removeAttribute("aria-hidden");
  splash.innerHTML = markup();
  const audible = launchSoundAudible();
  const sound = createLaunchSound(!audible);
  const mute = splash.querySelector<HTMLButtonElement>(".launch-mute")!;
  const timers: number[] = [];
  let finished = false;

  const paintMute = () => {
    const on = launchSoundAudible();
    mute.setAttribute("aria-pressed", String(!on));
    mute.querySelector("span")!.textContent = on ? "Mute" : "Unmute";
    mute.title = `${on ? "Mute" : "Unmute"} the launch sound (M)`;
  };
  const toggleMute = () => {
    if (mute.hidden) return;
    const on = !launchSoundAudible();
    saveLaunchSound(on);
    sound?.setMuted(!on);
    paintMute();
  };
  const cleanUp = () => {
    window.removeEventListener("keydown", onKey, true);
    splash.removeEventListener("click", onClick);
    timers.forEach((timer) => window.clearTimeout(timer));
  };
  const finish = () => {
    if (finished) return;
    finished = true;
    cleanUp();
    done();
  };
  const skip = () => {
    if (finished) return;
    sound?.stop();
    reveal();
    finish();
  };
  const onKey = (event: KeyboardEvent) => {
    // Leave system and app shortcuts alone, and let Tab reach the mute button.
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (["Tab", "Shift"].includes(event.key)) return;
    if (
      document.activeElement === mute &&
      (event.key === "Enter" || event.key === " ")
    )
      return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key.toLowerCase() === "m") {
      if (!event.repeat) toggleMute();
    } else skip();
  };
  const onClick = (event: MouseEvent) => {
    if (mute.contains(event.target as Node)) toggleMute();
    else skip();
  };
  // With every AGE sound off there is nothing to mute here.
  mute.hidden = !loadSoundsEnabled();
  paintMute();
  window.addEventListener("keydown", onKey, true);
  splash.addEventListener("click", onClick);

  const running = (await sound?.ready) ?? false;
  if (finished) return;
  if (running) sound?.begin();
  else sound?.stop();
  splash.classList.add("launch-play");
  timers.push(
    window.setTimeout(() => {
      // Aim the mark at the logo in the title bar.
      const mark = splash.querySelector<HTMLElement>(".launch-mark")!;
      const target = document
        .querySelector(".mk-bar img")
        ?.getBoundingClientRect();
      if (target?.width) {
        const from = mark.getBoundingClientRect();
        mark.style.setProperty(
          "--launch-x",
          `${target.left + target.width / 2 - from.left - from.width / 2}px`,
        );
        mark.style.setProperty(
          "--launch-y",
          `${target.top + target.height / 2 - from.top - from.height / 2}px`,
        );
        mark.style.setProperty(
          "--launch-scale",
          String(target.width / from.width),
        );
      }
      splash.classList.add("launch-out");
      reveal();
    }, LAUNCH.flight),
    window.setTimeout(finish, LAUNCH.end),
  );
}
