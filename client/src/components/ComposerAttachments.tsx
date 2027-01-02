import { Paperclip } from "lucide";
import { View } from "nsh";
import type { ViewRef } from "nsh";
import { t } from "nsh/i18n";
import { chooseFiles } from "../attachment-input";
import { about, finderPaths, isPicture } from "../attachments";
import { showFirstInFinder } from "../reveal";
import type { DraftBox } from "../store/drafts";
import { AttachmentTile } from "../ui/attachment-tile";
import { Button } from "../ui/button";

/** Whether the message has files, added or being prepared. Then it can be sent without text. */
export const hasFiles = (box: DraftBox) =>
  (box.draft()?.attachments.length ?? 0) > 0 || box.files.preparing().length > 0;

/** Whether a file is still being prepared, which keeps the message from being sent. */
export const isPreparing = (box: DraftBox) => box.files.preparing().length > 0;

/** The files of a message, above its text: those that are added, then those being prepared. */
export function ComposerAttachments(props: { box: DraftBox }) {
  const tiles = new Map<string, ViewRef>();
  const attachments = () => props.box.draft()?.attachments ?? [];
  const keys = () => [
    ...attachments().map((attachment) => attachment.id),
    ...props.box.files.preparing().map((item) => item.key),
  ];
  // The focus goes to the next tile, as it does in the gallery, so that the keyboard is not lost.
  const removeKeeping = (key: string, hadFocus: boolean, drop: () => void) => {
    const before = keys();
    const index = before.indexOf(key);
    drop();
    if (!hadFocus) return;
    const left = before.filter((other) => other !== key);
    const next = left[Math.min(index, left.length - 1)];
    if (next !== undefined) tiles.get(next)?.focus();
  };
  return (
    <View testID="composer-attachments" class="flex-row flex-wrap gap-2 p-2">
      <Each of={attachments()} key={(attachment) => attachment.id}>
        {(item) => {
          const attachment = item();
          return (
            <AttachmentTile
              name={attachment.name}
              about={about(attachment)}
              picture={isPicture(attachment) ? attachment.copy : undefined}
              folder={attachment.kind === "folder"}
              onOpen={() => void showFirstInFinder(finderPaths(attachment))}
              onRemove={(hadFocus) =>
                removeKeeping(attachment.id, hadFocus, () =>
                  props.box.files.remove(attachment.id),
                )
              }
              ref={(tile) => tiles.set(attachment.id, tile)}
            />
          );
        }}
      </Each>
      <Each of={props.box.files.preparing()} key={(item) => item.key}>
        {(item) => {
          const preparing = item();
          return (
            <AttachmentTile
              name={preparing.name}
              about={t("attachment.preparing")}
              preparing
              onOpen={() => {}}
              onRemove={(hadFocus) =>
                removeKeeping(preparing.key, hadFocus, () => props.box.files.cancel(preparing.key))
              }
              ref={(tile) => tiles.set(preparing.key, tile)}
            />
          );
        }}
      </Each>
    </View>
  );
}

/** The paperclip: chooses files to add to the message. */
export function AttachButton(props: { box: DraftBox }) {
  return (
    <Button
      label={t("attachment.attach")}
      icon={Paperclip}
      iconOnly
      variant="ghost"
      size="small"
      onPress={() => void chooseFiles(props.box.files)}
    />
  );
}
