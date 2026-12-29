import { signal } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import { Dialog } from "../ui/dialog";
import { TextField } from "../ui/text-field";
import { Section } from "./Section";

export function Dialogs(props: { onChoose: (name: string) => void }) {
  const open = signal(false);
  const name = signal("");
  const create = () => {
    open.set(false);
    props.onChoose(t("gallery.dialogs.create"));
  };
  return (
    <Section title={t("gallery.dialogs.title")}>
      <Button
        label={t("gallery.dialogs.open")}
        variant="outline"
        class="self-start"
        onPress={() => open.set(true)}
      />
      <Dialog
        open={open()}
        onOpenChange={(next) => open.set(next)}
        title={t("gallery.dialogs.newSession")}
        description={t("gallery.dialogs.description")}
        actions={
          <>
            <Button
              label={t("gallery.dialogs.cancel")}
              variant="outline"
              onPress={() => open.set(false)}
            />
            <Button label={t("gallery.dialogs.create")} onPress={create} />
          </>
        }
      >
        <TextField
          label={t("gallery.dialogs.name")}
          value={name()}
          onChange={(value) => name.set(value)}
          onSubmit={create}
        />
      </Dialog>
    </Section>
  );
}
