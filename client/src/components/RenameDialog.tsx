import { announce, computed, effect } from "nsh";
import { t } from "nsh/i18n";
import { leaveTitle, saveTitle, writeTitle } from "../store/renaming";
import type { Renaming } from "../store/renaming";
import { session } from "../store/sessions";
import { Button } from "../ui/button";
import { Dialog } from "../ui/dialog";
import { Notice } from "../ui/notice";
import { TextField } from "../ui/text-field";

/** In characters. The host refuses a longer one. */
const LONGEST_TITLE = 200;

/** Asks for the title of a session. Without one that gets it, the dialog is closed. */
export function RenameDialog(props: { asked: Renaming | null }) {
  // While the dialog fades away it still shows the title.
  const shown = computed<Renaming | null>((last) => props.asked ?? last ?? null);
  const isSaving = () => Boolean(shown()?.isSaving);
  return (
    <Dialog
      open={props.asked !== null}
      onOpenChange={(isOpen) => {
        if (!isOpen) leaveTitle();
      }}
      title={t("rename.title")}
      busy={isSaving()}
      actions={
        <>
          <Button
            label={t("rename.cancel")}
            variant="outline"
            disabled={isSaving()}
            onPress={leaveTitle}
          />
          <Button label={t("rename.yes")} loading={isSaving()} onPress={() => void saveTitle()} />
        </>
      }
    >
      <TextField
        label={t("rename.field")}
        description={t("rename.hint")}
        value={shown()?.title ?? ""}
        placeholder={session(shown()?.session ?? "")?.automaticTitle}
        maxLength={LONGEST_TITLE}
        autoFocus
        // After another question, people go on with what they have begun.
        selectsOnFocus={shown()?.title === shown()?.before}
        onChange={writeTitle}
        onSubmit={() => void saveTitle()}
      />
      <If when={shown()?.problem}>
        {(problem) => <NotRenamed why={problem().reason ?? undefined} />}
      </If>
    </Dialog>
  );
}

function NotRenamed(props: { why?: string }) {
  effect(() => announce(t("rename.failed")));
  return <Notice tone="destructive" title={t("rename.failed")} text={props.why} />;
}
