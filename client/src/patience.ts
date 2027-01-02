import { cleanup, computed, effect, linkedSignal, signal } from "nsh";

const PATIENCE = 300;

/** Whether something takes so long that a person should know. Until then nothing flickers. */
export function takesLong(isDone: () => boolean) {
  const isLong = signal(false);
  effect(() => {
    if (isDone()) return;
    const timer = setTimeout(() => isLong.set(true), PATIENCE);
    cleanup(() => clearTimeout(timer));
  });
  return () => isLong() && !isDone();
}

/** Longer than a double click at its usual speed. */
const CALM = 700;

/** Whether this has been true for so long that a press is meant for what the person sees now. */
export function hasLasted(holds: () => boolean) {
  const isHeld = computed(holds);
  // It waits again each time.
  const isCalm = linkedSignal(() => {
    isHeld();
    return false;
  });
  effect(() => {
    if (!isHeld()) return;
    const timer = setTimeout(() => isCalm.set(true), CALM);
    cleanup(() => clearTimeout(timer));
  });
  return () => isHeld() && isCalm();
}

/** Whether this has ended so recently that a press can still be meant for it. */
export function hasJustEnded(holds: () => boolean) {
  const isHeld = computed(holds);
  const wasHeld = computed<boolean>((before) => Boolean(before) || isHeld());
  const isLongOver = hasLasted(() => !isHeld());
  return () => wasHeld() && !isHeld() && !isLongOver();
}
