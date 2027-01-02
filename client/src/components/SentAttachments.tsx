import { View } from "nsh";
import type { Attachment } from "evomix-native";
import { about, finderPaths, isPicture } from "../attachments";
import { showFirstInFinder } from "../reveal";
import { AttachmentTile } from "../ui/attachment-tile";

export interface SentAttachmentsProps {
  attachments: readonly Attachment[];
  /** Opens the picture large. The one that was pressed is given. */
  onOpenPicture: (attachment: Attachment) => void;
}

/** What a person sent with a message: pictures in frames, files and folders as cards. */
export function SentAttachments(props: SentAttachmentsProps) {
  return (
    <View class="flex-row flex-wrap justify-end gap-2">
      <Each of={props.attachments} key={(attachment) => attachment.id}>
        {(attachment) => <SentTile attachment={attachment} onOpenPicture={props.onOpenPicture} />}
      </Each>
    </View>
  );
}

interface SentTileProps {
  attachment: () => Attachment;
  onOpenPicture: (attachment: Attachment) => void;
}

function SentTile(props: SentTileProps) {
  const attachment = () => props.attachment();
  return (
    <If when={isPicture(attachment())} else={<CardTile attachment={attachment} />}>
      <AttachmentTile
        framed
        name={attachment().name}
        about={about(attachment())}
        picture={attachment().copy ?? undefined}
        onOpen={() => props.onOpenPicture(attachment())}
      />
    </If>
  );
}

function CardTile(props: { attachment: () => Attachment }) {
  const attachment = () => props.attachment();
  return (
    <AttachmentTile
      name={attachment().name}
      about={about(attachment())}
      folder={attachment().kind === "folder"}
      onOpen={() => void showFirstInFinder(finderPaths(attachment()))}
    />
  );
}
