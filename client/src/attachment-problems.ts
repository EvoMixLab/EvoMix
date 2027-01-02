import { basename } from "path";
import { t } from "nsh/i18n";
import type { Problem } from "evomix-native";

/** Finds the name of an attachment of the message, for a problem that names one. */
type NameOf = (id: string) => string | undefined;

/** Whether a problem is about a file, so that it has a sentence of its own. */
export function isAttachmentProblem(problem: Problem): boolean {
  return problem.code.startsWith("attachment");
}

/** The name of the file that a problem is about: its own name, or the name of the attachment it names. */
function nameOf(problem: Problem, attachmentName: NameOf): string {
  if (problem.path !== null) return basename(problem.path);
  if (problem.attachment === null) return "";
  return attachmentName(problem.attachment) ?? problem.attachment;
}

/** One sentence about a problem with a file. A problem that is not about a file says what was refused. */
export function titleOf(problem: Problem, attachmentName: NameOf): string {
  const name = nameOf(problem, attachmentName);
  switch (problem.code) {
    case "attachmentMissing":
      return t("attachment.missing", { name });
    case "attachmentLarge":
      return t("attachment.large", { name });
    case "attachmentCount":
      return t("attachment.count");
    case "attachmentTotal":
      return t("attachment.total");
    case "attachmentRemove":
      return t("attachment.removeFailed", { name });
    case "attachmentLeftovers":
      return t("attachment.leftovers");
    case "attachmentAccess":
    case "attachmentSlow":
    case "attachmentKind":
    case "attachmentName":
    case "attachmentDamaged":
    case "attachmentStore":
    case "attachmentLink":
      return t("attachment.generic", { name, reason: problem.reason ?? "" });
    default:
      return t("refusal.database");
  }
}

/** The sentences of several problems, in the order they happened. */
function titlesOf(problems: Problem[], attachmentName: NameOf): string[] {
  return problems.map((problem) => titleOf(problem, attachmentName));
}

/** One sentence for one problem. Several problems get `many`, with each sentence under it. */
export function noticeFor(
  problems: Problem[],
  attachmentName: NameOf,
  many: string,
): { title: string; text?: string } {
  const titles = titlesOf(problems, attachmentName);
  const [only] = titles;
  if (titles.length === 1 && only !== undefined) return { title: only };
  return { title: many, text: titles.join("\n") };
}
