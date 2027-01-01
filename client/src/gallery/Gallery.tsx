import { ArrowLeft } from "lucide";
import { Scroll, signal, Text, View } from "nsh";
import { t } from "nsh/i18n";
import { Button } from "../ui/button";
import { Attachments } from "./Attachments";
import { Buttons } from "./Buttons";
import { Choices } from "./Choices";
import { Composers } from "./Composers";
import { Dialogs } from "./Dialogs";
import { ExactTexts } from "./ExactTexts";
import { Lists } from "./Lists";
import { Menus } from "./Menus";
import { Messages } from "./Messages";
import { Notices } from "./Notices";
import { TabsDemo } from "./TabsDemo";
import { Terminals } from "./Terminals";
import { TextFields } from "./TextFields";

/** Every control of `src/ui` in every state, for looking at them in a development build. */
export function Gallery(props: { onBack: () => void }) {
  const chosen = signal("");
  return (
    <Scroll class="w-full flex-1" contentClass="gap-8 p-6">
      <View class="flex-row items-start justify-between">
        <View class="gap-1">
          <Text class="text-xl font-semibold text-foreground">{t("gallery.title")}</Text>
          <Text class="text-sm text-muted-foreground">
            {chosen() ? t("gallery.chosen", { name: chosen() }) : ""}
          </Text>
        </View>
        <Button
          label={t("gallery.back")}
          icon={ArrowLeft}
          variant="outline"
          size="small"
          onPress={() => props.onBack()}
        />
      </View>
      <Buttons onChoose={(name) => chosen.set(name)} />
      <Choices />
      <TextFields onChoose={(name) => chosen.set(name)} />
      <Menus onChoose={(name) => chosen.set(name)} />
      <Dialogs onChoose={(name) => chosen.set(name)} />
      <TabsDemo />
      <Lists />
      <Notices onChoose={(name) => chosen.set(name)} />
      <Composers onChoose={(name) => chosen.set(name)} />
      <Attachments onChoose={(name) => chosen.set(name)} />
      <Messages />
      <ExactTexts onChoose={(name) => chosen.set(name)} />
      <Terminals />
    </Scroll>
  );
}
