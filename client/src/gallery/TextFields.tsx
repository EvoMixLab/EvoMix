import { signal, View } from "nsh";
import { t } from "nsh/i18n";
import { TextField } from "../ui/text-field";
import { Section } from "./Section";

export function TextFields(props: { onChoose: (name: string) => void }) {
  const name = signal("");
  const notes = signal("");
  const locked = signal(t("gallery.fields.lockedValue"));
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
          value={locked()}
          onChange={(value) => locked.set(value)}
          disabled
        />
      </View>
    </Section>
  );
}
