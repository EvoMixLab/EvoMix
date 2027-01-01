import { cleanup, context, keymap } from "nsh";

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

/** Gives the keyboard focus to the view that gets it when something in here goes away with it. */
export const FocusHome = context<() => void>(() => {});

/**
 * For a view that can go away with the keyboard focus, because nsh 0.11.1 tells nobody then that it
 * is lost. Without `onLost`, the nearest `FocusHome` gets it.
 */
export function whenFocusGoes(onLost: () => void = FocusHome()) {
  let hasFocus = false;
  cleanup(() => {
    if (hasFocus) onLost();
  });
  return {
    onFocusIn: () => {
      hasFocus = true;
    },
    onFocusOut: () => {
      hasFocus = false;
    },
  };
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
