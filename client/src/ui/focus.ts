import { cleanup, keymap } from "nsh";

/**
 * A multi-line field keeps Tab from its key listeners, so bind it while the field has the focus.
 * Passing the key on still marks keyboard use, which shows the next control's focus ring.
 */
export function bindFocusKeys(onFocus?: () => void, onBlur?: () => void) {
  let remove: (() => void) | undefined;
  const focused = () => {
    onFocus?.();
    remove?.();
    remove = keymap.bind("tab", () => {}, { passThrough: true });
  };
  const blurred = () => {
    onBlur?.();
    remove?.();
    remove = undefined;
  };
  cleanup(blurred);
  return { focused, blurred };
}
