import { signal, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import { TextField } from "../ui/text-field";
import { Section } from "./Section";

export function TextFields(props: { onChoose: (name: string) => void }) {
  const name = signal("");
  const notes = signal("");
  const branch = signal("");
  const token = signal("");
  const create = () => props.onChoose(branch());
  const unchanged = () => {};
  return (
    <Section title={t("gallery.fields.title")}>
      <View class="w-full max-w-sm gap-4">
        <TextField
          label={t("gallery.fields.name")}
          value={name()}
          placeholder={t("gallery.fields.namePlaceholder")}
          onChange={(value) => name.set(value)}
          onSubmit={() => props.onChoose(name())}
        />
        <TextField
          label={t("gallery.fields.branch")}
          value={branch()}
          onChange={(value) => branch.set(value)}
          onSubmit={create}
          trailing={
            <Button label={t("gallery.fields.createBranch")} variant="outline" onPress={create} />
          }
        />
        <TextField
          label={t("gallery.fields.token")}
          value={token()}
          description={t("gallery.fields.tokenHint")}
          secret
          onChange={(value) => token.set(value)}
        />
        <TextField
          label={t("gallery.fields.folder")}
          value={t("gallery.fields.folderValue")}
          onChange={unchanged}
          error={t("gallery.fields.folderError")}
        />
        <TextField
          label={t("gallery.fields.notes")}
          value={notes()}
          description={t("gallery.fields.notesHint")}
          multiline
          onChange={(value) => notes.set(value)}
        />
        <TextField
          label={t("gallery.fields.locked")}
          value={t("gallery.fields.lockedValue")}
          onChange={unchanged}
          disabled
        />
      </View>
    </Section>
  );
}
