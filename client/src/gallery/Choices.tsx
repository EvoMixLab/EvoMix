import { signal, View } from "nsh";
import { t } from "nsh/i18n";
import { Checkbox } from "../ui/checkbox";
import { TextField } from "../ui/text-field";
import { Section } from "./Section";

export function Choices() {
  return (
    <Section title={t("gallery.choices.title")}>
      <View class="w-full max-w-xl gap-3">
        <Permissions />
        <OwnTest />
      </View>
    </Section>
  );
}

function Permissions() {
  const allowed = signal(false);
  return (
    <>
      <Checkbox
        label={t("gallery.choices.host")}
        details={[t("gallery.choices.hostScope"), t("gallery.choices.untilQuit")]}
        checked={allowed()}
        onChange={(checked) => allowed.set(checked)}
      />
      <Checkbox label={t("gallery.choices.rights")} checked disabled onChange={() => {}} />
    </>
  );
}

/** An answer in one's own words: whoever writes one has chosen it. */
function OwnTest() {
  const chosen = signal(false);
  const words = signal("");
  return (
    <Checkbox
      label={t("gallery.choices.own")}
      checked={chosen()}
      onChange={(checked) => chosen.set(checked)}
    >
      <TextField
        label={t("gallery.choices.ownTest")}
        value={words()}
        onChange={(value) => {
          words.set(value);
          chosen.set(value !== "");
        }}
      />
    </Checkbox>
  );
}
