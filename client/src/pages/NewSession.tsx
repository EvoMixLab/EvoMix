import { cleanup, effect, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { t } from "nsh/i18n";
import { AgentMenu } from "../components/AgentMenu";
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
  return (
    <View class="flex-1">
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
                leading={
                  <View class="shrink flex-row flex-wrap items-center">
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
