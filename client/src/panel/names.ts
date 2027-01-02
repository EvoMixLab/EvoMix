import type { Address, Exact } from "evomix-native";
import { size } from "../format";
import { runs } from "../ui/exact-runs";
import type { ExactPiece } from "../ui/exact-runs";

/** A longer name hides what stands behind it. */
const MOST_OF_A_NAME = 80;

/** Chinese, Japanese and Korean letters and emoji are as wide as two others. */
const WIDE =
  /[\u1100-\u115f\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe6f\uff01-\uff60\uffe0-\uffe6\u{1f300}-\u{1faff}\u{20000}-\u{3fffd}]/u;

/** How many letters of usual width have as much room. */
export const width = (name: string) =>
  Array.from(name).reduce((all, letter) => all + (WIDE.test(letter) ? 2 : 1), 0);

/** A text of an agent in one flow, where a mark says how much is missing in the middle. */
export function flow({ pieces, end, missing }: Exact): readonly ExactPiece[] {
  if (missing === 0) return pieces;
  return [...pieces, { kind: "gap", text: size(missing), count: 1 }, ...end];
}

/** A text of an agent in a title, a label or a line, where its marks have no color. */
export const plain = (text: Exact) =>
  runs(flow(text))
    .map((run) => run.text)
    .join("");

/** As many of these letters, from the first one on, as have so much room. */
function fitting(letters: readonly string[], most: number): string[] {
  const shown: string[] = [];
  let room = most;
  for (const letter of letters) {
    room -= width(letter);
    if (room < 0) break;
    shown.push(letter);
  }
  return shown;
}

/** A name that an agent has given, which can have any length. */
export function shortName(name: Exact, most = MOST_OF_A_NAME): string {
  const letters = Array.from(plain(name));
  const shown = fitting(letters, most);
  return shown.length < letters.length ? `${shown.join("")}…` : shown.join("");
}

/** Who is behind an address: its host, or what there is instead if nobody can say which it is. */
export function hostName({ start, host, technical }: Address, most = MOST_OF_A_NAME): string {
  const letters = Array.from(plain(host) || (technical ?? "")).reverse();
  // The end of a host says whose it is, so a long one loses its beginning.
  const shown = fitting(letters, most);
  const isShort = shown.length < letters.length;
  const name = shown.reverse().join("");
  return isShort ? `…${name}` : name || shortName(start, most);
}
