import { cleanup, keymap } from "nsh";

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
