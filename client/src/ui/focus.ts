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

/** Pass Tab and caret keys on while the field has focus, so they mark keyboard use without being taken. */
export function bindFocusKeys(onFocus?: () => void, onBlur?: () => void, onKey?: () => void) {
  let remove: (() => void) | undefined;
  const focused = () => {
    onFocus?.();
    remove?.();
    remove = keymap.bind(
      {
        tab: () => {},
        ...Object.fromEntries(CARET_KEYS.map((key) => [key, () => onKey?.()])),
      },
      { passThrough: true, when: "always" },
    );
  };
  const blurred = () => {
    onBlur?.();
    remove?.();
    remove = undefined;
  };
  cleanup(blurred);
  return { focused, blurred };
}
