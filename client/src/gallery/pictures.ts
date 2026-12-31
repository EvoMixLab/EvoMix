// Drawings for the gallery, so that it needs no files.

function drawing(width: number, height: number, shapes: string): string {
  const head = `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}">`;
  return `data:image/svg+xml;utf8,${encodeURIComponent(`${head}${shapes}</svg>`)}`;
}

/** A wide one: a page with a form whose button is too wide. */
export const LOGIN = drawing(
  1440,
  900,
  '<rect width="1440" height="900" fill="#eef1f6"/><rect width="1440" height="72" fill="#ffffff"/>' +
    '<rect x="520" y="200" width="400" height="500" rx="16" fill="#ffffff"/>' +
    '<rect x="560" y="300" width="320" height="48" rx="8" fill="#dfe4ee"/>' +
    '<rect x="560" y="400" width="320" height="48" rx="8" fill="#dfe4ee"/>' +
    '<rect x="560" y="540" width="440" height="60" rx="8" fill="#4263eb"/>',
);

/** A tall one: three boxes with lines between them. */
export const WHITEBOARD = drawing(
  600,
  900,
  '<rect width="600" height="900" fill="#d8dce3"/><g fill="none" stroke="#2f4a9e" stroke-width="8">' +
    '<rect x="80" y="100" width="200" height="120"/><rect x="320" y="380" width="200" height="120"/>' +
    '<rect x="80" y="660" width="200" height="120"/><path d="M180 220 L400 380 M400 500 L200 660"/></g>',
);

/** The address of a picture that has gone. */
export const GONE = "file:///no/such/old.png";
