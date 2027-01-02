import { t } from "nsh/i18n";
import type {
  AgentKind,
  Detail,
  Exact,
  FileChange,
  Offer,
  OpenRequest,
  Right,
} from "evomix-native";
import { folderName, formatCount, list, shortPath } from "../format";
import { runs, spokenText } from "../ui/exact-runs";
import type { ExactPiece } from "../ui/exact-runs";
import { question } from "../components/request-text";

/** A longer name hides what stands behind it. */
const MOST_OF_A_NAME = 80;
/** With more lines than this, nobody sees at once how many there are. */
const FEW_LINES = 5;

/** A text of an agent in a title, a label or a line, where its marks have no color. */
export function plain({ pieces, end, missing }: Exact): string {
  const parts = [...runs(pieces), ...runs(end)].map(({ text }) => text);
  if (missing > 0) parts.splice(runs(pieces).length, 0, "…");
  return parts.join("");
}

/** A name that an agent has given, which can have any length. */
function shortName(name: Exact): string {
  const letters = Array.from(plain(name));
  if (letters.length <= MOST_OF_A_NAME) return letters.join("");
  return `${letters.slice(0, MOST_OF_A_NAME).join("")}…`;
}

/** Who asks: the agent, or its subagent. */
export function asker({ subagent }: OpenRequest, agent: string): string {
  return subagent === null ? agent : shortName(subagent);
}

/** What the agent asks, such as "Codex wants to run a command". */
export function title({ topic, files, subagent }: OpenRequest, agent: string): string {
  const name = subagent && shortName(subagent);
  const subject = { topic, summary: "", count: files.length, subagent: name, server: null };
  return question(subject, agent);
}

/** What screen readers say when the request comes into view: its title and what it is about. */
export function announcement(request: OpenRequest, agent: string, folder: string): string {
  const { text, files } = request;
  const paths = list(files.map(({ path }) => spokenText(pathPieces(path, folder))));
  const summary = text ? spokenText(text.pieces).split("\n", 1)[0]! : paths;
  return t("request.about", { title: title(request, agent), summary });
}

/** Nobody but the system can put a program there, so its name says which one it is. */
const SYSTEM_FOLDER = /^\/(usr\/)?bin\//;

/** Where and how a command runs, in one line. */
export function circumstances({ text, folder, shell }: OpenRequest): string {
  const place = folder && shortPath(plain(folder));
  const program = shell && plain(shell).replace(SYSTEM_FOLDER, "");
  const where = program
    ? t("panel.folderAndShell", { folder: place ?? "", shell: program })
    : t("panel.folder", { folder: place ?? "" });
  const lines = text?.lines ?? 0;
  const length = lines > FEW_LINES ? t("panel.lines", { count: formatCount(lines) }) : "";
  return [place && where, length].filter(Boolean).join(t("separator"));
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

/** What else the agent has said. Its own names stay if EvoMix does not know them. */
export function detailText({ name, value }: Detail): string {
  const known = name.original;
  if (known === "grantRoot" || known === "environmentId") {
    return t(`panel.${known}`, { value: shortPath(plain(value)) });
  }
  const said = plain(value);
  if (said === "") return t("panel.emptyDetail", { name: plain(name) });
  return t("panel.detail", { name: plain(name), value: said });
}

/** A path as people know it: from the folder of the session, or from their own folder. */
export function pathPieces({ pieces }: Exact, folder: string): ExactPiece[] {
  const [first, ...others] = pieces;
  if (first?.kind !== "text") return pieces;
  const inside = `${folder}/`;
  const isInside = first.text.startsWith(inside);
  const text = isInside ? first.text.slice(inside.length) : shortPath(first.text);
  return [{ ...first, text }, ...others];
}

/** What happens to a file, unless its content changes. */
export function fate({ kind, to }: FileChange): string {
  if (kind === "create") return t("panel.new");
  if (kind === "delete") return t("panel.deleted");
  return to ? t("panel.moved", { path: shortPath(plain(to)) }) : "";
}

/** Why somebody should look twice at a file. */
export function fileWarnings(file: FileChange, folder: string): string[] {
  const { isOutside, leadsTo, path, to, toLeadsTo } = file;
  return [
    isOutside ? t("panel.outside", { folder: folderName(folder) }) : "",
    leadsTo ? t("panel.leadsTo", { path: shortPath(plain(leadsTo)) }) : "",
    toLeadsTo ? t("panel.leadsTo", { path: shortPath(plain(toLeadsTo)) }) : "",
    [path, to, leadsTo, toLeadsTo].some((name) => name?.hasMarks) ? t("ui.hasHidden") : "",
  ].filter(Boolean);
}

/** Whether a line has marks for what nobody would see. Boxes and files say so themselves. */
export function hasHidden(request: OpenRequest): boolean {
  const { subagent, reason, folder, shell, rights, details } = request;
  const names = rights.map(({ name }) => name);
  const said = details.flatMap(({ name, value }) => [name, value]);
  const shown = [subagent, reason, folder, shell, ...names, ...said];
  return shown.some((text) => text?.hasMarks);
}

/** What follows after a plain refusal. `hasMessage` is a message that waits for the agent. */
export function refusalHint(request: OpenRequest, agent: string, hasMessage: boolean): string {
  if (!request.refusals.endsTurn) return t("panel.withoutThis", { who: asker(request, agent) });
  return hasMessage ? t("panel.takesMessage", { agent }) : t("panel.stops", { agent });
}

/** What the person can allow for the session. */
export function offerText({ kind }: Offer, { files }: OpenRequest): string {
  if (kind === "sameCommand") return t("offer.sameCommand");
  // A moved file has two places.
  const places = files.flatMap(({ path, to }) => (to ? [path, to] : [path]));
  const count = new Set(places.map(plain)).size;
  return count > 1 ? t("offer.sameFiles", { count: formatCount(count) }) : t("offer.sameFile");
}

/** How far it goes, and how long it lasts. */
export function offerLimits(offer: Offer, request: OpenRequest, agent: string): string {
  const isCommand = offer.kind === "sameCommand";
  const places = offer.texts.length > 0 ? t("offer.onlyFolder") : t("offer.anyFolder");
  const limits = [
    isCommand ? places : "",
    request.onlySubagent ? t("offer.onlySubagent") : "",
    t("offer.until", { agent }),
  ];
  return limits.filter(Boolean).join(" ");
}
