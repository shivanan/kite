import type { Kind } from "./chips";
import type { Attached } from "./compose";

/** A file somewhere in the conversation, as `attachments.rs` finds it. */
export interface Includable {
  /** The email it came in. */
  message: number;
  sender: string;
  day: string;
  kind: Kind;
  /** 2 or more when an earlier email had a different file with this name. */
  version: number;
  /** A later email has the same file. */
  repeated: boolean;
  file: Attached;
}
