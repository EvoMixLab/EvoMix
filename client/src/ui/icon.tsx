import type { IconNode } from "lucide";
import { Image } from "nsh";

const HEAD =
  '<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">';

function svg(icon: IconNode): string {
  const shapes = icon.map(([tag, attributes]) => {
    const written = Object.entries(attributes).map(([name, value]) => `${name}="${value}"`);
    return `<${tag} ${written.join(" ")}/>`;
  });
  return `${HEAD}${shapes.join("")}</svg>`;
}

/** A Lucide icon in the color of its `tint-*` class. */
export function Icon(props: { icon: IconNode; class?: string; testID?: string }) {
  return (
    <Image
      testID={props.testID}
      class={props.class ?? "size-4 tint-foreground"}
      src={`data:image/svg+xml;utf8,${encodeURIComponent(svg(props.icon))}`}
    />
  );
}
