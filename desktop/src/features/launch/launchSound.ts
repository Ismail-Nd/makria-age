/**
 * The launch sound, synthesized so it needs no audio files, codecs or licences.
 * Times are seconds from the start of the intro and match LAUNCH in launchIntro.ts.
 */
export const LAUNCH_SOUND_SECONDS = 4.6;

/** Four strokes trace the mark, one blip each. */
const STROKES = [0.05, 0.3, 0.5, 0.65];
const IMPACT = 0.95;
const TITLE = 1.8;
const FLIGHT = 2.45;
const LANDING = 2.95;

function noise(ctx: BaseAudioContext, seconds: number) {
  const buffer = ctx.createBuffer(
    1,
    Math.ceil(ctx.sampleRate * seconds),
    ctx.sampleRate,
  );
  const data = buffer.getChannelData(0);
  for (let i = 0; i < data.length; i++) data[i] = Math.random() * 2 - 1;
  const source = ctx.createBufferSource();
  source.buffer = buffer;
  return source;
}

/** A dark three-second hall: decaying stereo noise. */
function hall(ctx: BaseAudioContext) {
  const length = ctx.sampleRate * 3;
  const buffer = ctx.createBuffer(2, length, ctx.sampleRate);
  for (let channel = 0; channel < 2; channel++) {
    const data = buffer.getChannelData(channel);
    let smooth = 0;
    for (let i = 0; i < length; i++) {
      smooth += (Math.random() * 2 - 1 - smooth) * 0.35;
      data[i] = smooth * (1 - i / length) ** 3;
    }
  }
  const convolver = ctx.createConvolver();
  convolver.buffer = buffer;
  return convolver;
}

export function scheduleLaunchSound(
  ctx: BaseAudioContext,
  out: AudioNode,
  start: number,
) {
  const limiter = ctx.createDynamicsCompressor();
  limiter.threshold.value = -10;
  limiter.ratio.value = 8;
  limiter.connect(out);
  const reverb = hall(ctx);
  const wet = ctx.createGain();
  wet.gain.value = 0.5;
  reverb.connect(wet).connect(limiter);

  /** Percussive gain envelope, sent dry and to the hall. */
  const voice = (at: number, peak: number, attack: number, decay: number) => {
    const gain = ctx.createGain();
    const t = start + at;
    gain.gain.setValueAtTime(0.0001, t);
    gain.gain.exponentialRampToValueAtTime(peak, t + attack);
    gain.gain.exponentialRampToValueAtTime(0.0001, t + attack + decay);
    gain.connect(limiter);
    gain.connect(reverb);
    return gain;
  };
  const tone = (
    type: OscillatorType,
    at: number,
    from: number,
    to: number,
    glide: number,
    peak: number,
    attack: number,
    decay: number,
    detune = 0,
  ) => {
    const osc = ctx.createOscillator();
    osc.type = type;
    osc.detune.value = detune;
    osc.frequency.setValueAtTime(from, start + at);
    osc.frequency.exponentialRampToValueAtTime(to, start + at + glide);
    osc.connect(voice(at, peak, attack, decay));
    osc.start(start + at);
    osc.stop(start + at + attack + decay + 0.05);
  };
  const sweep = (
    at: number,
    seconds: number,
    from: number,
    to: number,
    q: number,
    peak: number,
    attack: number,
  ) => {
    const source = noise(ctx, seconds + 0.1);
    const filter = ctx.createBiquadFilter();
    filter.type = "bandpass";
    filter.Q.value = q;
    filter.frequency.setValueAtTime(from, start + at);
    filter.frequency.exponentialRampToValueAtTime(to, start + at + seconds);
    source.connect(filter).connect(voice(at, peak, attack, seconds - attack));
    source.start(start + at);
  };

  // Power-up: a rising sweep over a swelling drone.
  sweep(0, IMPACT, 180, 5200, 1.4, 0.32, IMPACT - 0.06);
  tone("sawtooth", 0, 41, 82, IMPACT, 0.07, IMPACT - 0.05, 0.12, -7);
  tone("sawtooth", 0, 41, 82, IMPACT, 0.07, IMPACT - 0.05, 0.12, 7);
  // One laser-like blip as each line of the mark starts drawing.
  STROKES.forEach((at, i) =>
    tone("sine", at, 2400 + i * 420, 900 + i * 180, 0.09, 0.1, 0.004, 0.14),
  );
  // Impact: sub drop, body and crack.
  tone("sine", IMPACT, 150, 36, 0.35, 0.95, 0.005, 1.5);
  tone("triangle", IMPACT, 220, 60, 0.12, 0.35, 0.003, 0.3);
  sweep(IMPACT, 0.5, 2600, 160, 0.6, 0.55, 0.004);
  // A wide D chord blooms out of it.
  [146.83, 220, 293.66, 440, 659.26].forEach((note, i) => {
    tone("triangle", IMPACT + 0.03, note, note, 0.1, 0.075, 0.12, 2.2, i * 2);
    tone(
      "sine",
      IMPACT + 0.05,
      note * 2,
      note * 2,
      0.1,
      0.025,
      0.3,
      1.9,
      -i * 2,
    );
  });
  // The title lands on two bright notes.
  tone("sine", TITLE, 1174.66, 1174.66, 0.1, 0.12, 0.004, 0.5);
  tone("sine", TITLE + 0.09, 1760, 1760, 0.1, 0.12, 0.004, 0.9);
  // The mark flies to the title bar and clicks into place.
  sweep(FLIGHT, LANDING - FLIGHT, 3400, 500, 1.1, 0.26, 0.12);
  tone("sine", LANDING, 520, 340, 0.05, 0.22, 0.002, 0.12);
}

export type LaunchSound = {
  /** Resolves when audio is running, or false when the system will not play it in time. */
  ready: Promise<boolean>;
  begin: () => void;
  setMuted: (muted: boolean) => void;
  stop: () => void;
};

const LEVEL = 0.6;

export function createLaunchSound(muted: boolean): LaunchSound | null {
  const Context =
    typeof window === "undefined" ? undefined : window.AudioContext;
  if (!Context) return null;
  let ctx: AudioContext;
  try {
    ctx = new Context();
  } catch {
    return null;
  }
  const master = ctx.createGain();
  master.gain.value = muted ? 0 : LEVEL;
  master.connect(ctx.destination);
  let closed = false;
  const close = () => {
    if (closed) return;
    closed = true;
    void ctx.close().catch(() => undefined);
  };
  const ramp = (value: number, seconds: number) => {
    if (closed) return;
    master.gain.cancelScheduledValues(ctx.currentTime);
    master.gain.setTargetAtTime(value, ctx.currentTime, seconds / 3);
  };
  return {
    ready: Promise.race([
      ctx.resume().then(() => ctx.state === "running"),
      new Promise<boolean>((done) => setTimeout(() => done(false), 400)),
    ]).catch(() => false),
    begin: () => {
      scheduleLaunchSound(ctx, master, ctx.currentTime + 0.02);
      setTimeout(close, LAUNCH_SOUND_SECONDS * 1000);
    },
    setMuted: (next) => ramp(next ? 0 : LEVEL, 0.06),
    stop: () => {
      ramp(0, 0.25);
      setTimeout(close, 400);
    },
  };
}
