import { ChevronLeft, ChevronRight } from "lucide";
import { computed, Image, keymap, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Dialog as BaseDialog } from "nsh/base";
import { t } from "nsh/i18n";
import { FileName, useBroken } from "./attachment-tile";
import { Button } from "./button";

const BOX =
  "m-auto h-[90%] w-[90%] gap-3 rounded-xl border border-border bg-popover p-4 shadow-2xl";

interface Picture {
  id: string;
  name: string;
  picture: string;
}

export interface PictureDialogProps {
  pictures: readonly Picture[];
  /** The identifier of the one that shows. If there is none or it has gone, the dialog is closed. */
  shown: string | null;
  /** A person goes to another one, or closes the dialog. */
  onShow: (shown: string | null) => void;
  /** The buttons, the one that closes last. */
  actions: JSX.Element;
}

/** A picture as large as the window allows, with the ones before and after it. */
export function PictureDialog(props: PictureDialogProps) {
  const index = () => props.pictures.findIndex((it) => it.id === props.shown);
  // The last one stays while the dialog fades out.
  const shown = computed<(Picture & { index: number }) | undefined>((last) => {
    const found = props.pictures[index()];
    return found ? { ...found, index: index() } : last;
  });
  const name = () => shown()?.name ?? "";
  const { isBroken, failed } = useBroken(() => shown()?.picture);
  return (
    <BaseDialog
      open={index() >= 0}
      animation="fade"
      accessibilityLabel={name()}
      backdropClass="bg-scrim"
      class={BOX}
      onOpenChange={({ open }) => {
        if (!open) props.onShow(null);
      }}
    >
      <FileName name={name()} class="text-lg font-semibold text-foreground" />
      <View class="flex-1 items-center justify-center overflow-hidden rounded-md bg-secondary">
        <If
          when={isBroken()}
          else={
            <Image
              class="size-full object-contain"
              role="image"
              accessibilityLabel={t("attachment.picture", { name: name() })}
              src={shown()?.picture}
              onError={failed}
            />
          }
        >
          <Text class="text-sm text-muted-foreground">{t("attachment.broken")}</Text>
        </If>
      </View>
      <View class="flex-row flex-wrap items-center gap-2">
        <If when={props.pictures.length > 1}>
          <Steps pictures={props.pictures} index={shown()?.index ?? 0} onShow={props.onShow} />
        </If>
        <View class="flex-1" />
        {props.actions}
      </View>
    </BaseDialog>
  );
}

function Steps(props: {
  pictures: readonly Picture[];
  index: number;
  onShow: (shown: string) => void;
}) {
  const before = () => props.pictures[props.index - 1];
  const after = () => props.pictures[props.index + 1];
  const go = (next: Picture | undefined) => {
    if (next) props.onShow(next.id);
  };
  const back = () => go(before());
  const forth = () => go(after());
  keymap.bind({ left: back, right: forth });
  return (
    <>
      <Button
        label={t("attachment.previous")}
        icon={ChevronLeft}
        iconOnly
        variant="ghost"
        size="small"
        disabled={!before()}
        onPress={back}
      />
      <Text class="text-xs text-muted-foreground">
        {t("attachment.position", { number: props.index + 1, count: props.pictures.length })}
      </Text>
      <Button
        label={t("attachment.next")}
        icon={ChevronRight}
        iconOnly
        variant="ghost"
        size="small"
        disabled={!after()}
        onPress={forth}
      />
    </>
  );
}
