// Usage: AGE_CHROMIUM=... node tests/browser/age-launch-film.mjs <output dir> [light]
// Films the launch intro frame by frame and renders its sound, then joins them with ffmpeg.
import { execFileSync } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { createServer } from "vite";
import { chromium } from "@playwright/test";

const out = process.argv[2];
if (!out) throw new Error("Pass an output directory.");
const theme = process.argv[3] === "light" ? "light" : "dark";
mkdirSync(`${out}/frames`, { recursive: true });
const port = 1443;
const server = await createServer({
  logLevel: "error",
  server: { host: "127.0.0.1", port, strictPort: true, hmr: false },
});
await server.listen();
const browser = await chromium.launch({
  executablePath: process.env.AGE_CHROMIUM,
  args: ["--autoplay-policy=no-user-gesture-required"],
});
const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
page.on("pageerror", (e) => {
  console.error(e);
  process.exitCode = 1;
});
const base = `http://127.0.0.1:${port}/tests/browser/age-design.html?${theme}`;

// Sound: render offline to a WAV and check its levels.
await page.goto(base);
const { samples, peak, last } = await page.evaluate(async () => {
  const { scheduleLaunchSound, LAUNCH_SOUND_SECONDS } =
    await import("/src/features/launch/launchSound.ts");
  const rate = 44100;
  const ctx = new OfflineAudioContext(2, rate * LAUNCH_SOUND_SECONDS, rate);
  const gain = ctx.createGain();
  gain.gain.value = 0.6;
  gain.connect(ctx.destination);
  scheduleLaunchSound(ctx, gain, 0.02);
  const audio = await ctx.startRendering();
  const [l, r] = [audio.getChannelData(0), audio.getChannelData(1)];
  let peak = 0;
  const samples = [];
  for (let i = 0; i < l.length; i++)
    for (const v of [l[i], r[i]]) {
      peak = Math.max(peak, Math.abs(v));
      samples.push(Math.round(Math.max(-1, Math.min(1, v)) * 32767));
    }
  const last = Math.max(...l.slice(-2000).map(Math.abs));
  return { samples, peak, last };
});
const wav = Buffer.alloc(44 + samples.length * 2);
wav.write("RIFF", 0);
wav.writeUInt32LE(36 + samples.length * 2, 4);
wav.write("WAVEfmt ", 8);
wav.writeUInt32LE(16, 16);
wav.writeUInt16LE(1, 20);
wav.writeUInt16LE(2, 22);
wav.writeUInt32LE(44100, 24);
wav.writeUInt32LE(44100 * 4, 28);
wav.writeUInt16LE(4, 32);
wav.writeUInt16LE(16, 34);
wav.write("data", 36);
wav.writeUInt32LE(samples.length * 2, 40);
samples.forEach((v, i) => wav.writeInt16LE(v, 44 + i * 2));
writeFileSync(`${out}/launch.wav`, wav);
console.log(`sound peak ${peak.toFixed(2)}, tail ${last.toFixed(5)}`);
if (peak > 0.98 || peak < 0.1 || last > 0.01) process.exitCode = 1;

// Picture: step a fake clock so every frame is exact.
await page.clock.install();
await page.goto(`${base}&launch`);
for (let i = 0; i < 100; i++) {
  if (await page.locator(".launch-play").count()) break;
  await page.clock.runFor(5);
  await page.waitForTimeout(20);
}
const fps = 60;
const seen = "__t";
for (let frame = 0; frame < fps * 4.6; frame++) {
  if (frame) await page.clock.runFor(frame % 3 ? 17 : 16);
  await page.evaluate(
    ([step, seen]) => {
      for (const a of document.getAnimations()) {
        a.pause();
        a[seen] = a[seen] === undefined ? 0 : a[seen] + step;
        const end = a.effect.getComputedTiming().endTime;
        if (a[seen] >= end) a.finish();
        else a.currentTime = a[seen];
      }
    },
    [1000 / fps, seen],
  );
  await page.screenshot({
    path: `${out}/frames/${String(frame).padStart(4, "0")}.jpg`,
    type: "jpeg",
    quality: 92,
  });
}
if (await page.locator("#boot-splash").count()) {
  console.error("The splash was not removed.");
  process.exitCode = 1;
}
execFileSync("ffmpeg", [
  ...["-v", "error", "-y", "-framerate", String(fps)],
  ...["-i", `${out}/frames/%04d.jpg`, "-i", `${out}/launch.wav`],
  ...["-c:v", "libx264", "-crf", "18", "-pix_fmt", "yuv420p"],
  ...["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"],
  `${out}/launch-${theme}.mp4`,
]);
await browser.close();
await server.close();
