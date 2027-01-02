import { t } from "nsh/i18n";
import type { AgentKind, Detail, Exact, OpenRequest, Right } from "evomix-native";
import { duration, formatCount, list, named, quoted, shortPath } from "../format";
import { spokenText } from "../ui/exact-runs";
import type { ExactPiece } from "../ui/exact-runs";
import { title as about, question } from "../components/request-text";
import type { Subject } from "../components/request-text";
import { pathPieces, placesOf, wholePath } from "./file-text";
import { flow, hostName, plain, shortName, width } from "./names";

/** With more lines than this, nobody sees at once how many there are. */
const FEW_LINES = 5;

/** With more letters of names in the title, the smallest window has no room for the buttons. */
const MOST_OF_NAMES = 60;

/** Who asks: the agent, or its subagent. */
export function asker({ subagent }: OpenRequest, agent: string): string {
  return subagent === null ? agent : named(shortName(subagent));
}

const NAMES = ["subagent", "server", "tool"] as const;

/** Where the agent wants to connect to. The titles of other requests do not say it. */
const hostOf = ({ topic, address }: OpenRequest, most: number) =>
  topic === "connect" && address ? hostName(address, most) : "";

/** So many letters of each name have room in the title. */
function share(request: OpenRequest): number {
  const names = NAMES.flatMap((whose) => request[whose] ?? []).map(plain);
  const all = [...names, hostOf(request, MOST_OF_NAMES)].filter(Boolean);
  const letters = width(all.join(""));
  return letters > MOST_OF_NAMES ? Math.floor(MOST_OF_NAMES / all.length) : letters;
}

function subject(request: OpenRequest): Subject {
  const { topic, files, subagent, server, tool } = request;
  const most = share(request);
  return {
    topic,
    summary: tool ? shortName(tool, most) : hostOf(request, most),
    count: files.length,
    subagent: subagent && shortName(subagent, most),
    server: server && shortName(server, most),
  };
}

/** What the agent asks, such as "Codex wants to run a command". */
export const title = (request: OpenRequest, agent: string) => question(subject(request), agent);

/** The names that the title does not show as they are, each with what it belongs to. */
export function longNames(request: OpenRequest): string[] {
  const most = share(request);
  return NAMES.flatMap((whose) => {
    const name = request[whose];
    if (!name || quoted(shortName(name, most)) === plain(name)) return [];
    return t(`panel.fullName.${whose}`, { name: plain(name) });
  });
}

/** What screen readers say when the request comes into view: its title and what it is about. */
export function announcement(request: OpenRequest, agent: string, folder: string): string {
  const summary = spokenSummary(request, folder);
  return about({ ...subject(request), ...(summary && { summary }) }, agent);
}

/** Empty if the title says it already. */
function spokenSummary(request: OpenRequest, folder: string): string {
  const { topic, text, files, address, rights } = request;
  if (topic === "read" && text) return spokenText(wholePath(text));
  if (text) {
    const [line = ""] = spokenText(firstLine(text)).split("\n", 1);
    // Only a plan has headings. In a command, the sign begins a comment.
    return (topic === "plan" ? line.replace(/^#+ /, "") : line).trimEnd();
  }
  if (address) return spokenText([address.start, address.host, address.end].flatMap(flow));
  if (files.length > 0) return list(files.map(({ path }) => spokenText(pathPieces(path, folder))));
  return list(rights.map(rightText));
}

/** A Return ends the first line of an input, and is a part of it. */
function firstLine({ pieces }: Exact): readonly ExactPiece[] {
  const end = pieces.findIndex(({ kind }) => kind === "return");
  return end < 0 ? pieces : pieces.slice(0, end + 1);
}

/** Where and how the agent does it, in one line. */
export function circumstances(request: OpenRequest): string {
  const { topic, target, protocol } = request;
  if (protocol) return t("panel.over", { protocol: plain(protocol) });
  if (!target) return placeOf(request);
  return topic === "plan" ? shortPath(plain(target)) : t("panel.into", { program: plain(target) });
}

/** Nobody but the system can put a program there, so its name says which one it is. */
const SYSTEM_FOLDER = /^\/(usr\/)?bin\//;

function placeOf({ text, folder, shell }: OpenRequest): string {
  if (!folder) return "";
  const place = shortPath(plain(folder));
  const program = shell && plain(shell).replace(SYSTEM_FOLDER, "");
  const where = program
    ? t("panel.folderAndShell", { folder: place, shell: program })
    : t("panel.folder", { folder: place });
  const lines = text?.lines ?? 0;
  if (lines <= FEW_LINES) return where;
  return [where, t("panel.lines", { count: formatCount(lines) })].join(t("separator"));
}

/** Codex does not say that a command leaves its sandbox, so EvoMix says it of each without rights. */
export function unsaidRights({ topic, rights }: OpenRequest, agent: AgentKind): string {
  if (agent !== "codex" || topic !== "command" || rights.length > 0) return "";
  return t("panel.noSandbox", { agent: t(`agents.${agent}`) });
}

/** Such as "Write in ~/Library/Caches". */
export function rightText({ kind, place, name }: Right): string {
  if (kind === "network" || place === null) return t("right.network");
  const where = place === "project" && name ? "projectFolder" : place;
  return t(`right.${kind}.${where}`, { name: name ? shortPath(plain(name)) : "" });
}

/**
 * What else the agent has said, or nothing if it says that something is as always. Its own names
 * stay if EvoMix does not know them.
 */
export function detailText({ name, value }: Detail): string {
  const said = plain(value);
  if (said === "") return t("panel.emptyDetail", { name: plain(name) });
  switch (name.original) {
    case "grantRoot":
    case "environmentId":
      return t(`panel.${name.original}`, { value: shortPath(said) });
    case "run_in_background":
    case "dangerouslyDisableSandbox":
      if (said === "false") return "";
      if (said === "true") return t(`panel.${name.original}`);
      break;
    case "timeout":
      if (/^\d+$/.test(said)) return t("panel.timeout", { time: duration(Number(said)) });
  }
  return t("panel.detail", { name: plain(name), value: said });
}

/** The texts of an agent in the lines of the panel, and in the labels of the offers. */
function lines(request: OpenRequest): (Exact | null)[] {
  const { subagent, server, tool, target, protocol, folder, shell } = request;
  const { reason, about, rights, input, details, offers } = request;
  const names = [...rights, ...input].map(({ name }) => name);
  const said = details.flatMap(({ name, value }) => [name, value]);
  const offered = offers.flatMap(({ kind, texts, commands }) =>
    kind === "rules" ? [] : [...texts, ...commands],
  );
  const alone = [subagent, server, tool, target, protocol, folder, shell, reason, about];
  return [...alone, ...names, ...said, ...offered];
}

/** Whether a line has marks for what nobody would see. Boxes, files and rules say so themselves. */
export const hasHidden = (request: OpenRequest): boolean =>
  lines(request).some((text) => text?.hasMarks);

/** Whether only a mark says that a part is missing. Larger texts have a button in their gap. */
export function hasGap(request: OpenRequest): boolean {
  const { topic, text, address, files, offers } = request;
  const path = topic === "read" ? text : null;
  const parts = address ? [address.start, address.host, address.end] : [];
  const places = files.flatMap(placesOf);
  const rules = offers.flatMap(({ texts }) => texts);
  const marked = [...lines(request), path, ...parts, ...places, ...rules];
  return marked.some((text) => text !== null && text.missing > 0);
}

/** What follows after a plain refusal. `hasMessage` is a message that waits for the agent. */
export function refusalHint(request: OpenRequest, agent: string, hasMessage: boolean): string {
  if (!request.refusals.endsTurn) return t("panel.withoutThis", { who: asker(request, agent) });
  return hasMessage ? t("panel.takesMessage", { agent }) : t("panel.stops", { agent });
}
