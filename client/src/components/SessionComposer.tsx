import { LoaderCircle } from "lucide";
import { Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { AgentKind, SessionState } from "evomix-native";
import { pasteInto } from "../attachment-input";
import type { DraftBox } from "../store/drafts";
import { isAtWork } from "../store/sessions";
import { Composer } from "../ui/composer";
import { Icon } from "../ui/icon";
import { AttachButton, ComposerAttachments, hasFiles, isPreparing } from "./ComposerAttachments";
import { Column } from "./Column";
import { DraftNotices } from "./DraftNotices";

export interface SessionComposerProps {
  box: DraftBox;
  agent: AgentKind;
  state: SessionState;
  isStopping: boolean;
  autoFocus?: boolean;
  /** Shown while files are dragged over the page. */
  dropHint?: string;
  onSend: () => void;
  onStop: () => void;
  /** Page Up or Page Down was pressed in the text field. */
  onPage: (to: "up" | "down") => void;
}

/** Where a person goes on with a session, or stops its agent. */
export function SessionComposer(props: SessionComposerProps) {
  const label = () => t("session.message", { agent: t(`agents.${props.agent}`) });
  return (
    <Column>
      <View class="gap-2 pb-5 pt-1">
        <If when={props.state === "working"}>
          <View class="flex-row items-center gap-2">
            <Icon
              icon={LoaderCircle}
              class="size-4 animate-spin tint-muted-foreground motion-reduce:animate-none"
            />
            <Text class="text-xs text-muted-foreground">{t("session.working")}</Text>
          </View>
        </If>
        <DraftNotices box={props.box} agent={props.agent} />
        <If when={props.box.draft()}>
          {(draft) => (
            <Composer
              label={label()}
              placeholder={label()}
              autoFocus={props.autoFocus}
              value={draft().text}
              onChange={(text) => props.box.change({ text })}
              onSend={props.onSend}
              canSend={!props.box.isSending() && !isPreparing(props.box)}
              hasMore={hasFiles(props.box)}
              above={hasFiles(props.box) ? <ComposerAttachments box={props.box} /> : undefined}
              leading={<AttachButton box={props.box} />}
              onPaste={(pasted) => pasteInto(props.box, pasted)}
              dropHint={props.dropHint}
              working={isAtWork(props.state) || props.isStopping}
              stopping={props.isStopping}
              stopHint={t("session.stopHint")}
              onStop={props.onStop}
              onPage={props.onPage}
            />
          )}
        </If>
      </View>
    </Column>
  );
}
