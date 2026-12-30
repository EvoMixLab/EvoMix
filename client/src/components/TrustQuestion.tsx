import { computed, Text, View } from "nsh";
import { t } from "nsh/i18n";
import type { Problem } from "evomix-native";
import { folderName, shortPath } from "../format";
import { agents } from "../store/agents";
import { Button } from "../ui/button";
import { Dialog } from "../ui/dialog";

export interface TrustQuestionProps {
  /** The problem `notTrusted`. Without one, the question is closed. */
  asked: Problem | null;
  onAnswer: (isTrusted: boolean) => void;
}

/** Asks before an agent may work in a folder. Closing it says no. */
export function TrustQuestion(props: TrustQuestionProps) {
  // While the dialog fades away it still shows the folder.
  const shown = computed<Problem | null>((last) => props.asked ?? last ?? null);
  const path = () => shown()?.path ?? "";
  // Only Claude Code takes the answer for the whole repository.
  const repository = () => {
    const isThere = agents()?.agents.some((report) => {
      return report.agent === "claudeCode" && report.status !== "missing";
    });
    return isThere ? shown()?.repository : null;
  };
  return (
    <Dialog
      open={props.asked !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) props.onAnswer(false);
      }}
      title={t("trust.title", { folder: folderName(path()) })}
      description={t("trust.text")}
      actions={
        <>
          <Button
            label={t("trust.cancel")}
            variant="outline"
            onPress={() => props.onAnswer(false)}
          />
          <Button label={t("trust.start")} onPress={() => props.onAnswer(true)} />
        </>
      }
    >
      <View class="gap-2">
        <Text class="select-text font-mono text-sm text-foreground">{path()}</Text>
        <If when={repository()}>
          {(root) => (
            <Text class="text-sm text-muted-foreground">
              {t("trust.repository", { repository: shortPath(root()) })}
            </Text>
          )}
        </If>
        <Text class="text-sm text-muted-foreground">{t("trust.once")}</Text>
      </View>
    </Dialog>
  );
}
