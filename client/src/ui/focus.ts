import { cleanup, keymap } from "nsh";

const CARET_KEYS = ["left", "right", "up", "down", "home", "end"];

/**
 * A multi-line field keeps Tab and the caret keys from its key listeners, so bind them while it has
 * the focus. Passing them on marks keyboard use without taking the keys from the field.
 */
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
