import { signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Checkbox } from "../ui/checkbox";
import { RadioGroup } from "../ui/radio-group";
import { TextField } from "../ui/text-field";
import { Section } from "./Section";

export function Choices() {
  return (
    <Section title={t("gallery.choices.title")}>
      <View class="w-full max-w-xl gap-3">
        <Permissions />
        <OwnTest />
        <Lifetime />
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
      <Checkbox
        label={t("gallery.choices.rights")}
        details={[t("gallery.choices.untilQuit")]}
        checked
        disabled
        onChange={() => {}}
      />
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
        isLabelHidden
        value={words()}
        onChange={(value) => {
          words.set(value);
          chosen.set(value !== "");
        }}
      />
    </Checkbox>
  );
}

function Lifetime() {
  const chosen = signal<string | null>(null);
  const words = signal("");
  const options = () => [
    {
      value: "day",
      label: t("gallery.choices.day"),
      details: [t("gallery.choices.dayHint")],
    },
    {
      value: "month",
      label: t("gallery.choices.month"),
      details: [t("gallery.choices.monthHint")],
    },
    {
      value: "own",
      label: t("gallery.choices.own"),
      content: (
        <TextField
          label={t("gallery.choices.ownTime")}
          isLabelHidden
          value={words()}
          onChange={(value) => {
            words.set(value);
            chosen.set("own");
          }}
        />
      ),
    },
  ];
  return (
    <View class="gap-2">
      <Text class="text-sm font-medium text-foreground">{t("gallery.choices.lifetime")}</Text>
      <RadioGroup
        label={t("gallery.choices.lifetime")}
        options={options()}
        value={chosen()}
        onChange={(value) => chosen.set(value)}
      />
    </View>
  );
}
