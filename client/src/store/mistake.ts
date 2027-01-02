import type { Problem } from "evomix-native";

/** The host answers with what it knows to go wrong. A call that fails is a mistake in EvoMix. */
export function mistake(error: unknown): Problem {
  return {
    code: "database",
    path: null,
    reason: String(error),
    repository: null,
    attachment: null,
  };
}
