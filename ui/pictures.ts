// Pictures inside the text of an email. A saved draft refers to them the way emails do, as `cid:<name>@kite.invalid`.
// On screen they come from Kite's own folder.

const FOLDER = "kite-image://localhost/outgoing/";
const OWN = "@kite.invalid";

export const isOwnPicture = (contentId: string | null) => !!contentId?.endsWith(OWN);

export const toShown = (html: string) => html.replace(/\bsrc="cid:([\w-]+)@kite\.invalid"/g, `src="${FOLDER}$1"`);
/** The size of text without one. The browser needs a number to go back to it, but each mail program has a usual size of its own. */
export const NORMAL_SIZE = "3";
export const toStored = (html: string) =>
  html.replace(/\bsrc="kite-image:\/\/localhost\/outgoing\/([\w-]+)"/g, `src="cid:$1${OWN}"`).replaceAll(/(<font\b[^>]*?) size="3"/g, "$1");

/** Every mail program shows these. */
const SAFE = ["image/png", "image/jpeg", "image/gif", "image/webp"];
/** macOS can read these, so they become one of the others. iPhone photos are the first kind. */
const CONVERTED: Record<string, string> = { heic: "image/jpeg", heif: "image/jpeg", avif: "image/jpeg", tiff: "image/png", tif: "image/png", bmp: "image/png" };
/** Outlook ignores the largest width a style allows, so big pictures say how wide they are. */
const WIDEST = 600;

export const dataUrl = (file: Blob) =>
  new Promise<string>((done, failed) => {
    const reader = new FileReader();
    reader.onload = () => done(reader.result as string);
    reader.onerror = () => failed(reader.error);
    reader.readAsDataURL(file);
  });

/** The picture in a file and how wide to show it, or `null` if it isn't one that belongs in an email's text. */
export async function readPicture(file: File): Promise<{ file: File; width: number } | null> {
  const [, stem, extension] = /^(.*?)\.?([^.]*)$/s.exec(file.name)!;
  const target = CONVERTED[file.type.replace("image/", "")] ?? CONVERTED[extension.toLowerCase()];
  if (!SAFE.includes(file.type) && !target) return null;
  try {
    const image = new Image();
    image.src = await dataUrl(file);
    await image.decode();
    const width = Math.min(image.naturalWidth, WIDEST);
    if (SAFE.includes(file.type)) return { file, width };
    const canvas = document.createElement("canvas");
    [canvas.width, canvas.height] = [image.naturalWidth, image.naturalHeight];
    canvas.getContext("2d")!.drawImage(image, 0, 0);
    const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, target, 0.9));
    return blob && { file: new File([blob], `${stem || "picture"}.${blob.type.replace("image/", "").replace("jpeg", "jpg")}`, { type: blob.type }), width };
  } catch {
    // It can still go along as a file.
    return null;
  }
}

/** The files in what was pasted or dropped. Word and Excel add a picture of the words they copy, which nobody wants. */
export function filesIn(data: DataTransfer | null) {
  const files = [...(data?.files ?? [])];
  const html = files.length ? data!.getData("text/html") : "";
  return html && new DOMParser().parseFromString(html, "text/html").body.textContent?.trim() ? [] : files;
}
