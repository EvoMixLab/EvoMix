import type { Address, Exact } from "evomix-native";
import { size } from "../format";
import { runs } from "../ui/exact-runs";
import type { ExactPiece } from "../ui/exact-runs";

/** A longer name hides what stands behind it. */
const MOST_OF_A_NAME = 80;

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

/** A name that an agent has given, which can have any length. */
export function shortName(name: Exact, most = MOST_OF_A_NAME): string {
  const letters = Array.from(plain(name));
  if (letters.length <= most) return letters.join("");
  return `${letters.slice(0, most).join("")}…`;
}

/** Who is behind an address: its host, or what there is instead if nobody can say which it is. */
export function hostName({ start, host, technical }: Address, most = MOST_OF_A_NAME): string {
  const letters = Array.from(plain(host) || (technical ?? ""));
  // The end of a host says whose it is, so a long one loses its beginning.
  if (letters.length > most) return `…${letters.slice(-most).join("")}`;
  return letters.join("") || shortName(start, most);
}
