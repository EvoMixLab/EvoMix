import type { Address, Exact } from "evomix-native";
import { runs } from "../ui/exact-runs";

/** A longer name hides what stands behind it. */
const MOST_OF_A_NAME = 80;

/** A text of an agent in a title, a label or a line, where its marks have no color. */
export function plain({ pieces, end, missing }: Exact): string {
  const parts = [...runs(pieces), ...runs(end)].map(({ text }) => text);
  if (missing > 0) parts.splice(runs(pieces).length, 0, "…");
  return parts.join("");
}

/** A name that an agent has given, which can have any length. */
export function shortName(name: Exact): string {
  const letters = Array.from(plain(name));
  if (letters.length <= MOST_OF_A_NAME) return letters.join("");
  return `${letters.slice(0, MOST_OF_A_NAME).join("")}…`;
}

/** Who is behind an address: its host, or what there is instead if nobody can say which it is. */
export function hostName({ start, host, technical }: Address): string {
  const letters = Array.from(plain(host));
  // The end of a host says whose it is, so a long one loses its beginning.
  if (letters.length > MOST_OF_A_NAME) return `…${letters.slice(-MOST_OF_A_NAME).join("")}`;
  return letters.join("") || technical || shortName(start);
}
