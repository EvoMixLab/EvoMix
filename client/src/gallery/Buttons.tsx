import { Share, Trash2 } from "lucide";
import { View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import type { ButtonVariant } from "../ui/button";
import { Section } from "./Section";

const KINDS: ButtonVariant[] = ["primary", "outline", "secondary", "ghost", "destructive"];

export function Buttons(props: { onChoose: (name: string) => void }) {
  const press = (name: string) => () => props.onChoose(name);
  return (
    <Section title={t("gallery.buttons.title")}>
      <View class="flex-row flex-wrap items-center gap-2">
        <Each of={KINDS}>
          {(kind) => (
            <Button
              label={t(`gallery.buttons.${kind()}`)}
              variant={kind()}
              onPress={press(t(`gallery.buttons.${kind()}`))}
            />
          )}
        </Each>
      </View>
      <View class="flex-row flex-wrap items-center gap-2">
        <Button
          label={t("gallery.buttons.small")}
          size="small"
          variant="outline"
          onPress={press(t("gallery.buttons.small"))}
        />
        <Button
          label={t("gallery.buttons.withIcon")}
          icon={Trash2}
          variant="outline"
          onPress={press(t("gallery.buttons.withIcon"))}
        />
        <Button
          label={t("gallery.buttons.remove")}
          icon={Trash2}
          iconOnly
          variant="ghost"
          onPress={press(t("gallery.buttons.remove"))}
        />
        <Button
          label={t("gallery.buttons.share")}
          icon={Share}
          iconOnly
          variant="ghost"
          tooltip={t("gallery.buttons.shareTip")}
          onPress={press(t("gallery.buttons.share"))}
        />
        <Button
          label={t("gallery.buttons.disabled")}
          disabled
          onPress={press(t("gallery.buttons.disabled"))}
        />
        <Button
          label={t("gallery.buttons.loading")}
          loading
          onPress={press(t("gallery.buttons.loading"))}
        />
      </View>
    </Section>
  );
}
