import { cleanup, effect, signal } from "nsh";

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
