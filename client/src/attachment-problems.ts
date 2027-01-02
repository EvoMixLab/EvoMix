import { basename } from "path";
import { t } from "nsh/i18n";
import type { Problem } from "evomix-native";
import { visibleName } from "./file-name";

/** Finds the name of an attachment of the message, for a problem that names one. */
type NameOf = (id: string) => string | undefined;

/** A title, and the text under it. */
export interface NoticeText {
  title: string;
  text?: string;
}

/**
 * The reason of data that is too large and is not a file, such as an attachment from Mail. It has to be
 * saved as a file first. The host does not tell this case apart, so the app sets this reason itself.
 */
export const NOT_SAVED_AS_FILE = "notSavedAsFile";

/** Whether a problem is about a file, so that it has a sentence of its own. */
export function isAttachmentProblem(problem: Problem): boolean {
  return problem.code.startsWith("attachment");
}

/** A problem that the app finds itself, such as a request that failed. Its reason says what went wrong. */
export function failure(code: Problem["code"], fields: Partial<Problem>, error: unknown): Problem {
  return { code, path: null, reason: String(error), repository: null, attachment: null, ...fields };
}

/** The name of the file that a problem is about: its own name, or the name of the attachment it names. */
function nameOf(problem: Problem, attachmentName: NameOf): string {
  if (problem.path !== null) return visibleName(basename(problem.path));
  if (problem.attachment === null) return "";
  return visibleName(attachmentName(problem.attachment) ?? problem.attachment);
}

/** A sentence, with the reason of the system after it. */
function withReason(sentence: string, reason: string | null): string {
  return reason ? `${sentence} ${reason}` : sentence;
}

/** One sentence about a problem with a file. A problem that is not about a file says what was refused. */
export function titleOf(problem: Problem, attachmentName: NameOf): string {
  const name = nameOf(problem, attachmentName);
  switch (problem.code) {
    case "attachmentMissing":
      return t("attachment.missing", { name });
    case "attachmentLarge":
      return problem.reason === NOT_SAVED_AS_FILE
        ? t("attachment.notSaved", { name })
        : t("attachment.largePicture", { name });
    case "attachmentCount":
      return t("attachment.count");
    case "attachmentTotal":
      return t("attachment.total");
    case "attachmentRemove":
      return withReason(t("attachment.removeTaken", { name }), problem.reason);
    case "attachmentLeftovers":
      return withReason(t("attachment.leftovers"), problem.reason);
    case "attachmentAccess":
      // A file that macOS refuses has no reason of its own, so the sentence says where to allow EvoMix.
      return withReason(
        name === "" ? t("attachment.cannotChoose") : t("attachment.cannotOpen", { name }),
        problem.reason ?? t("refusal.allow"),
      );
    case "attachmentSlow":
      return t("attachment.slow", { name });
    case "attachmentKind":
      return t("attachment.kind", { name });
    case "attachmentName":
      return t("attachment.name", { name });
    case "attachmentDamaged":
      return t("attachment.damaged", { name });
    case "attachmentStore":
      return withReason(t("attachment.notKept", { name }), problem.reason);
    case "attachmentLink":
      return t("attachment.link", { name });
    default:
      return t("refusal.database");
  }
}

/**
 * The notice of problems with files. One problem is its own title. Several get a title with their number,
 * and each sentence under it.
 */
export function noticeFor(problems: Problem[], attachmentName: NameOf): NoticeText {
  const titles = problems.map((problem) => titleOf(problem, attachmentName));
  const [only] = titles;
  if (titles.length === 1 && only !== undefined) return { title: only };
  return { title: t("attachment.notAddedMany", { count: titles.length }), text: titles.join("\n") };
}

/**
 * The notice of what cleaning up could not do. Called with at least one problem. If the folder of copies
 * cannot be looked at, only that shows. Otherwise the copies that are left are counted, and the reason
 * of the first follows.
 */
export function sweepNoticeFor(problems: Problem[]): NoticeText {
  const leftovers = problems.find((problem) => problem.code === "attachmentLeftovers");
  if (leftovers !== undefined) {
    return { title: t("attachment.leftovers"), text: leftovers.reason ?? undefined };
  }
  const [first] = problems;
  const title =
    problems.length === 1 ? t("attachment.oldOne") : t("attachment.oldMany", { count: problems.length });
  return { title, text: first?.reason ?? undefined };
}
