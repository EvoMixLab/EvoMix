import { t } from "nsh/i18n";
import type { GrantLine, Reply, RequestLine, RequestTopic } from "evomix-native";
import { folderName, formatCount, list, named, quoted, shortPath } from "../format";

/** The titles of these say already what they are about. */
const COMPLETE: readonly RequestTopic[] = ["connect", "tool", "terminal"];

/** What a row of its own says, such as "Codex wants to run a command: npm test". */
export function title(subject: Subject, agent: string): string {
  const { topic, summary } = subject;
  const asks = question(subject, agent);
  const isComplete = summary === "" || COMPLETE.includes(topic);
  return isComplete ? asks : t("request.about", { title: asks, summary });
}

/** What the question is about. */
export type Subject = Pick<RequestLine, "topic" | "summary" | "count" | "subagent" | "server">;

/** What the agent asks, such as "Codex wants to run a command". */
export function question(subject: Subject, agent: string): string {
  const { topic, summary, count, server } = subject;
  const who = asker(subject, agent);
  switch (topic) {
    case "change":
      return count > 1
        ? t("request.changes", { who, count: formatCount(count) })
        : t("request.change", { who });
    case "questions":
      return count > 1
        ? t("request.questions", { who, count: formatCount(count) })
        : t("request.question", { who });
    case "connect":
      return t("request.connect", { who, summary: named(summary) });
    case "tool":
      return server === null
        ? t("request.tool", { who, summary: quoted(summary) })
        : t("request.serverTool", { who, summary: quoted(summary), server: quoted(server) });
    default:
      return t(`request.${topic}`, { who });
  }
}

/** Who asks. A server asks for itself, also in the work of a subagent. */
function asker({ topic, subagent, server }: Subject, agent: string): string {
  const isOfServer = topic === "questions" || topic === "page";
  if (isOfServer && server !== null) return t("request.server", { server: quoted(server) });
  return subagent === null ? agent : t("request.subagent", { subagent: named(subagent), agent });
}

/** What was decided. An open request has nothing, and answers speak for themselves. */
export function decision(line: RequestLine, agent: string): string | undefined {
  switch (line.outcome) {
    case null:
      return undefined;
    case "allowed":
      return allowed(line);
    case "refused":
      return refused(line);
    case "replied":
      return line.replies.length > 0 ? undefined : t("decision.answered");
    case "over":
      return t("decision.over", { agent: line.subagent === null ? agent : named(line.subagent) });
    default:
      return t(`decision.${line.outcome}`);
  }
}

function allowed({ topic, grants, onlySubagent, subagent }: RequestLine): string {
  const permissions = list(grants.map(permission).filter(Boolean));
  if (topic === "page") return t("decision.opened");
  if (topic === "plan") {
    return permissions ? t("decision.approvedFor", { permissions }) : t("decision.approved");
  }
  if (grants.length === 0) return t("decision.once");
  if (onlySubagent && subagent !== null) {
    const name = named(subagent);
    return permissions
      ? t("decision.subagentFor", { subagent: name, permissions })
      : t("decision.subagent", { subagent: name });
  }
  return permissions ? t("decision.sessionFor", { permissions }) : t("decision.session");
}

/** What a grant covers, unless it is just what was asked. */
function permission({ kind, texts }: GrantLine): string {
  switch (kind) {
    case "same":
      return "";
    case "rules":
      return list(texts.map(named));
    case "folders": {
      const folders = list(texts.map((path) => named(shortPath(path))));
      return t("permission.folders", { folders });
    }
    case "moreFolders": {
      const folders = list(texts.map((path) => named(shortPath(path))));
      return t("permission.moreFolders", { folders });
    }
    case "fileChanges": {
      const folders = list(texts.map((path) => named(folderName(path))));
      return folders ? t("permission.fileChanges", { folders }) : t("permission.allFileChanges");
    }
  }
}

function refused({ topic, reason }: RequestLine): string {
  if (topic === "plan") {
    return reason === null ? t("decision.refusedPlan") : t("decision.change", { reason });
  }
  if (topic === "questions") {
    return reason === null ? t("decision.silent") : t("decision.said", { reason });
  }
  return reason === null ? t("decision.refused") : t("decision.refusedWith", { reason });
}

/** Whether a request says more than its call's state: a reason, a permission or a misfit. */
export function saysMore({ outcome, reason, grants }: RequestLine): boolean {
  return outcome === "misfit" || reason !== null || grants.length > 0;
}

/** "Yes", or what the person has written. */
export function answerText({ kind, words }: Reply): string {
  return kind === "words" ? words : t(`reply.${kind}`);
}
