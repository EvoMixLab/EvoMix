import { computed, signal, untracked } from "nsh";
import type { Accessor } from "nsh";
import { Host } from "evomix-native";
import type { Problem } from "evomix-native";

interface Question {
  problem: Problem;
  answer: (isTrusted: boolean) => void;
}

/** The first one is on the screen. */
const questions = signal<readonly Question[]>([]);

/** The folder that a person is asked about. */
export const askedAbout: Accessor<Problem | null> = computed(
  () => questions()[0]?.problem ?? null,
);

export function answer(isTrusted: boolean) {
  const [first, ...others] = untracked(questions);
  questions.set(others);
  first?.answer(isTrusted);
}

/**
 * Does something that needs a trusted folder. If nobody has said yes to the folder, it asks. After
 * a yes it does it again, and after a no it returns the problem `notTrusted`.
 */
export async function withTrust(
  attempt: () => Promise<Problem | null>,
): Promise<Problem | null> {
  const problem = await attempt();
  if (problem?.code !== "notTrusted" || problem.path === null) return problem;
  const isTrusted = await new Promise<boolean>((resolve) => {
    questions.set([...untracked(questions), { problem, answer: resolve }]);
  });
  if (!isTrusted) return problem;
  return (await Host.trust(problem.path)) ?? withTrust(attempt);
}
