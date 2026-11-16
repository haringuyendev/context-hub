import mammoth from "mammoth";
import { extractText as extractPdfText, getDocumentProxy } from "unpdf";
import { HttpError } from "./auth.ts";

export type Extracted = { text: string; reason?: "no_text" | "unsupported" };

/** A PDF with less text than this is treated as a scan with no text layer. */
const MIN_PDF_CHARS = 20;

/** Plain text of a submitted file, chosen by its extension (case-insensitive). */
export async function extractText(filename: string, bytes: Uint8Array): Promise<Extracted> {
  const ext = /\.([^.\\/]+)$/.exec(filename)?.[1].toLowerCase();
  switch (ext) {
    case "md":
    case "txt":
      return { text: new TextDecoder().decode(bytes) };
    case "pdf": {
      const text = await readPdf(bytes);
      return text.trim().length < MIN_PDF_CHARS ? { text, reason: "no_text" } : { text };
    }
    case "docx":
      return { text: await readDocx(bytes) };
    default:
      return { text: "", reason: "unsupported" };
  }
}

async function readPdf(bytes: Uint8Array): Promise<string> {
  try {
    // unpdf takes ownership of the buffer, so hand it a copy.
    const pdf = await getDocumentProxy(new Uint8Array(bytes), { verbosity: 0 }); // 0: no pdf.js console warnings
    const { text } = await extractPdfText(pdf, { mergePages: true });
    return text;
  } catch {
    throw new HttpError(422, "invalid_document");
  }
}

async function readDocx(bytes: Uint8Array): Promise<string> {
  try {
    return (await mammoth.extractRawText({ buffer: Buffer.from(bytes) })).value;
  } catch {
    throw new HttpError(422, "invalid_document");
  }
}
