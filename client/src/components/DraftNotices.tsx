import { announce, effect } from "nsh";
import { t } from "nsh/i18n";
import type { AgentKind, Problem } from "evomix-native";
import { visibleName } from "../file-name";
import { folderName } from "../format";
import { isAttachmentProblem, noticeFor, sweepNoticeFor, titleOf } from "../attachment-problems";
import type { DraftBox } from "../store/drafts";
import { Notice } from "../ui/notice";

/** Finds the name of an attachment of the message, for a problem that names one. */
type NameOf = (id: string) => string | undefined;

/** What keeps a text from being sent or stored. It stands above the composer with the text. */
export function DraftNotices(props: { box: DraftBox; agent: AgentKind | null }) {
  // An attachment that was taken out is no longer in the message, but the problem about its copy names it.
  const nameOf: NameOf = (id) =>
    props.box.draft()?.attachments.find((attachment) => attachment.id === id)?.name ??
    props.box.files.takenOutName(id);
  return (
    <>
      <If when={props.box.problem()}>
        {(refused) => <Refusal problem={refused()} agent={props.agent} nameOf={nameOf} />}
      </If>
      <If when={props.box.files.problems().length > 0}>
        <ProblemsNotice problems={props.box.files.problems()} nameOf={nameOf} />
      </If>
      <If when={props.box.unreadable() === "draft"}>
        <Notice tone="warning" title={t("draft.unreadable")} text={t("draft.unreadableText")} />
      </If>
      <If when={props.box.unreadable() === "attachments"}>
        <Notice
          tone="warning"
          title={t("draft.attachmentsUnreadable")}
          text={t("draft.attachmentsUnreadableText")}
        />
      </If>
      <If when={props.box.isFull()}>
        <Notice tone="warning" title={t("draft.full")} text={t("draft.fullText")} />
      </If>
    </>
  );
}

/** Problems with files, above the composer. */
function ProblemsNotice(props: { problems: Problem[]; nameOf: NameOf }) {
  const notice = () => noticeFor(props.problems, props.nameOf);
  effect(() => announce(notice().title));
  return <Notice tone="warning" title={notice().title} text={notice().text} />;
}

/** What cleaning up could not do. It stands below the sessions, until the person closes it. */
export function SweepNotice(props: { problems: Problem[]; onClose: () => void }) {
  const notice = () => sweepNoticeFor(props.problems);
  effect(() => announce(notice().title));
  return (
    <Notice
      tone="warning"
      title={notice().title}
      text={notice().text}
      actions={[{ label: t("ui.close"), onPress: props.onClose }]}
    />
  );
}

function Refusal(props: { problem: Problem; agent: AgentKind | null; nameOf: NameOf }) {
  const title = () => {
    const { code, path } = props.problem;
    if (isAttachmentProblem(props.problem)) return titleOf(props.problem, props.nameOf);
    if (code === "folder") return t("refusal.folder", { folder: visibleName(folderName(path ?? "")) });
    if (code === "tooLong") {
      const agent = props.agent === null ? "" : t(`agents.${props.agent}`);
      return t("refusal.tooLong", { agent });
    }
    // The other codes are about the file with the sessions.
    return t(code === "reused" ? "refusal.reused" : "refusal.database");
  };
  const text = () => {
    const { code, reason } = props.problem;
    // A sentence about a file already says why.
    if (isAttachmentProblem(props.problem)) return undefined;
    // macOS has no reason that would help.
    return reason ?? (code === "folder" ? t("refusal.allow") : undefined);
  };
  effect(() => announce(title()));
  return <Notice tone="destructive" title={title()} text={text()} />;
}
