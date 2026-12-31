import { ChevronLeft, ChevronRight } from "lucide";
import { computed, effect, Image, keymap, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Dialog as BaseDialog } from "nsh/base";
import { t } from "nsh/i18n";
import { FileName, useBroken } from "./attachment-tile";
import { Button } from "./button";

const BOX =
  "m-auto h-[90%] w-[90%] gap-3 rounded-xl border border-border bg-popover p-4 shadow-2xl";

export interface PictureDialogProps {
  pictures: readonly { name: string; picture: string }[];
  /** Which one shows. Without a number, the dialog is closed. */
  shown: number | null;
  /** A person goes to another one or closes the dialog, or the list has got too short. */
  onShow: (shown: number | null) => void;
  /** The buttons, the one that closes last. */
  actions: JSX.Element;
}

/** A picture as large as the window allows, with the ones before and after it. */
export function PictureDialog(props: PictureDialogProps) {
  const end = () => props.pictures.length - 1;
  // The last one stays while the dialog fades out.
  const index = computed<number>((last) => Math.max(0, Math.min(props.shown ?? last ?? 0, end())));
  const name = () => props.pictures[index()]?.name ?? "";
  const picture = () => props.pictures[index()]?.picture;
  const { isBroken, failed } = useBroken(picture);
  effect(() => {
    if (props.shown !== null && props.shown > end()) props.onShow(end() < 0 ? null : end());
  });
  return (
    <BaseDialog
      open={props.shown !== null && end() >= 0}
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
              src={picture()}
              onError={failed}
            />
          }
        >
          <Text class="text-sm text-muted-foreground">{t("attachment.broken")}</Text>
        </If>
      </View>
      <View class="flex-row flex-wrap items-center gap-2">
        <If when={props.pictures.length > 1}>
          <Steps index={index()} count={props.pictures.length} onStep={props.onShow} />
        </If>
        <View class="flex-1" />
        {props.actions}
      </View>
    </BaseDialog>
  );
}

function Steps(props: { index: number; count: number; onStep: (index: number) => void }) {
  const isFirst = () => props.index === 0;
  const isLast = () => props.index === props.count - 1;
  const back = () => {
    if (!isFirst()) props.onStep(props.index - 1);
  };
  const forth = () => {
    if (!isLast()) props.onStep(props.index + 1);
  };
  keymap.bind({ left: back, right: forth });
  return (
    <>
      <Button
        label={t("attachment.previous")}
        icon={ChevronLeft}
        iconOnly
        variant="ghost"
        size="small"
        disabled={isFirst()}
        onPress={back}
      />
      <Text class="text-xs text-muted-foreground">
        {t("attachment.position", { number: props.index + 1, count: props.count })}
      </Text>
      <Button
        label={t("attachment.next")}
        icon={ChevronRight}
        iconOnly
        variant="ghost"
        size="small"
        disabled={isLast()}
        onPress={forth}
      />
    </>
  );
}
