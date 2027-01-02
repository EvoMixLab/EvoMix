import { cleanup, context, effect, keymap, signal, untracked } from "nsh";

const CARET_KEYS = [
  "left",
  "right",
  "up",
  "down",
  "home",
  "end",
  "shift+left",
  "shift+right",
  "shift+up",
  "shift+down",
  "shift+home",
  "shift+end",
  "alt+left",
  "alt+right",
  "alt+up",
  "alt+down",
  "pageup",
  "pagedown",
];

/**
 * Pass Tab and caret keys on while the field has focus, so they mark keyboard use without being
 * taken. `onPage` takes Page Up and Page Down.
 */
export function bindFocusKeys(
  onFocus?: () => void,
  onBlur?: () => void,
  onKey?: () => void,
  onPage?: (to: "up" | "down") => void,
) {
  let remove: (() => void) | undefined;
  const page = (to: "up" | "down") => () => {
    onKey?.();
    onPage?.(to);
  };
  const focused = () => {
    onFocus?.();
    remove?.();
    const passOn = keymap.bind(
      {
        tab: () => {},
        ...Object.fromEntries(CARET_KEYS.map((key) => [key, () => onKey?.()])),
      },
      { passThrough: true, when: "always" },
    );
    // The newest binding of a key wins, so this one comes last.
    const takePages =
      onPage &&
      keymap.bind(
        { pageup: page("up"), pagedown: page("down") },
        { when: "always", repeat: true },
      );
    remove = () => {
      passOn();
      takePages?.();
    };
  };
  const blurred = () => {
    onBlur?.();
    remove?.();
    remove = undefined;
  };
  cleanup(blurred);
  return { focused, blurred };
}

/** What happens with the keyboard focus when something that has it goes away. */
export interface Home {
  /** Gives it to the view that gets it then. */
  passOn: () => void;
  /** Whether something in front, such as a dialog, has the focus and gives it back later. */
  isLent: () => boolean;
}

export const FocusHome = context<Home>({ passOn: () => {}, isLent: () => false });

/** Without a home of its own, a view has the nearest `FocusHome`. */
export interface FocusGoes extends Partial<Home> {
  /** Whether the view cannot have the focus any more, as a button that is off. */
  isOff?: () => boolean;
}

/**
 * For a view that can go away with the keyboard focus, which nsh 0.11.1 tells nobody, or be turned
 * off with it, when nsh says only that the focus has left.
 */
export function whenFocusGoes({ isOff, ...own }: FocusGoes = {}) {
  const home = { ...FocusHome(), ...own };
  let hasFocus = false;
  const lose = () => {
    if (hasFocus) home.passOn();
    hasFocus = false;
  };
  cleanup(lose);
  effect(() => {
    if (isOff?.()) untracked(lose);
  });
  return {
    onFocusIn: () => {
      hasFocus = true;
    },
    onFocusOut: () => {
      if (!home.isLent()) hasFocus = false;
    },
  };
}

/**
 * Behind a dialog, a button does not get the focus, and a text field would take its keys. So this runs
 * something once none stands in front any more. Of several, only the last one runs.
 */
export function onceUncovered(isCovered: () => boolean) {
  const next = signal<{ run: () => void } | null>(null);
  effect(() => {
    const goal = next();
    if (!goal || isCovered()) return;
    queueMicrotask(() => {
      // A newer one comes in a moment.
      if (untracked(next) !== goal) return;
      next.set(null);
      goal.run();
    });
  });
  // What should get the focus can show after what had it has gone.
  return (run: () => void) => queueMicrotask(() => next.set({ run }));
}

/**
 * Takes keys, also held ones, while the focus is in the view that gets what this returns. Of `once`,
 * a key that is held down counts only once.
 */
export function keysWithin(
  keys: Record<string, () => void>,
  once: Record<string, () => void> = {},
) {
  let remove: (() => void) | undefined;
  const leave = () => {
    remove?.();
    remove = undefined;
  };
  cleanup(leave);
  return {
    onFocusIn: () => {
      if (remove) return;
      const held = keymap.bind(keys, { when: "always", repeat: true });
      const single = keymap.bind(once, { when: "always" });
      remove = () => {
        held();
        single();
      };
    },
    onFocusOut: leave,
  };
}
