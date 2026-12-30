import { RotateCcw } from "lucide";
import { View } from "nsh";
import { t } from "nsh/i18n";
import { Notice } from "../ui/notice";
import { Section } from "./Section";

export function Notices(props: { onChoose: (name: string) => void }) {
  const choose = (name: string) => () => props.onChoose(name);
  const sendAgain = t("gallery.notices.sendAgain");
  const chooseAnother = t("gallery.notices.chooseAnother");
  return (
    <Section title={t("gallery.notices.title")}>
      <View testID="notices" class="w-full max-w-xl gap-3">
        <View testID="notice-destructive">
          <Notice
            tone="destructive"
            title={t("gallery.notices.destructive")}
            text={t("gallery.notices.destructiveText")}
            actions={[{ label: sendAgain, icon: RotateCcw, onPress: choose(sendAgain) }]}
          />
        </View>
        <View testID="notice-warning">
          <Notice
            tone="warning"
            title={t("gallery.notices.warning")}
            text={t("gallery.notices.warningText")}
            actions={[{ label: chooseAnother, onPress: choose(chooseAnother) }]}
          />
        </View>
        <View testID="notice-neutral">
          <Notice tone="neutral" title={t("gallery.notices.neutral")} />
        </View>
      </View>
    </Section>
  );
}
