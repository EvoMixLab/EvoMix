import { announce, cleanup, effect, signal, Text, View } from "nsh";
import type { InputRef } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { canTakeFiles, dropInto, pasteInto } from "../attachment-input";
import { AgentMenu } from "../components/AgentMenu";
import {
  AttachButton,
  ComposerAttachments,
  hasFiles,
} from "../components/ComposerAttachments";
import { DraftNotices } from "../components/DraftNotices";
import { FolderMenu } from "../components/FolderMenu";
import { ModelMenu } from "../components/ModelMenu";
import { Readiness } from "../components/Readiness";
import { storeDrafts } from "../store/drafts";
import { box, canStart, start } from "../store/new-session";
import { areKnown, session } from "../store/sessions";
import { Composer } from "../ui/composer";

/** Where a person writes what an agent should do. */
export function NewSession() {
  effect(() => {
    const sent = box.doubtful()?.setup;
    if (!sent || !areKnown()) return;
    const hasArrived = session(sent.session) !== undefined;
    queueMicrotask(() => box.settle(hasArrived));
  });
  cleanup(() => void storeDrafts());
  const dragging = signal(false);
  effect(() => {
    if (dragging()) announce(t("attachment.drop"));
  });
  let field: InputRef | undefined;
  return (
    <View
      class="flex-1"
      onFileDragEnter={() => dragging.set(canTakeFiles(box))}
      onFileDragLeave={() => dragging.set(false)}
      onFileDrop={(dropped) => {
        dragging.set(false);
        const links = dropInto(box, dropped);
        if (links !== "") field?.insertText(links);
      }}
    >
      <TitleBar class="h-12" />
      <View class="flex-1 items-center justify-center px-10 pb-12">
        <View class="w-full max-w-2xl gap-4">
          <Text class="text-center text-xl font-semibold text-foreground">
            {t("newSession.title")}
          </Text>
          {/* The one that was asked, even if it cannot be used any more. */}
          <DraftNotices box={box} agent={box.draft()?.setup?.agent ?? null} />
          <If when={box.draft()}>
            {(draft) => (
              <Composer
                label={t("newSession.title")}
                placeholder={t("newSession.placeholder")}
                autoFocus
                value={draft().text}
                onChange={(text) => box.change({ text })}
                onSend={() => void start()}
                canSend={canStart()}
                hasMore={hasFiles(box)}
                above={hasFiles(box) ? <ComposerAttachments box={box} /> : undefined}
                onPaste={(pasted) => pasteInto(box, pasted)}
                inputRef={(node) => (field = node)}
                dropHint={dragging() ? t("attachment.drop") : undefined}
                leading={
                  <View class="shrink flex-row flex-wrap items-center">
                    <AttachButton box={box} />
                    <FolderMenu />
                    <AgentMenu />
                    <ModelMenu />
                  </View>
                }
              />
            )}
          </If>
          <Readiness />
        </View>
      </View>
    </View>
  );
}
