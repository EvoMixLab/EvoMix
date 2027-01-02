/**
 * Characters that people cannot see, and the marks that turn writing the other way. Left in, they let
 * `gpj.exe` be read as `exe.jpg`, so they are left out of every name that people see.
 */
const HIDDEN = /[\p{Cc}\u061c\u200e\u200f\u2028-\u202e\u2066-\u2069]/gu;

/** A name as people see it: without the characters that would hide or reverse it. */
export function visibleName(name: string): string {
  return name.replace(HIDDEN, "");
}
