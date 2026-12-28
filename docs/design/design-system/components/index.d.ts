import type * as React from 'react';

export type Tone = 'mint' | 'sky' | 'lilac' | 'butter' | 'peach' | 'rose';
export type FileType = 'pdf' | 'image' | 'doc' | 'sheet' | 'slides' | 'zip' | 'other';
export type IconName = 'inbox' | 'star' | 'send' | 'draft' | 'archive' | 'trash' | 'clip' | 'search' | 'download' | 'eye' | 'jump' | 'reply' | 'forward' | 'tag' | 'clock' | 'compose' | 'chevron' | 'sort';

export interface IconProps { name: IconName; size?: number; filled?: boolean; className?: string }
export declare function Icon(props: IconProps): React.ReactElement;

export interface ButtonProps extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: 'quiet' | 'primary' | 'ghost' | 'danger';
  size?: 'md' | 'sm';
  icon?: IconName;
  /** A key or a sequence of keys, e.g. "E" or ["⌘", "↵"]. */
  shortcut?: string | string[];
}
export declare function Button(props: ButtonProps): React.ReactElement;

export interface KbdProps { keys: string[]; label?: string; className?: string }
export declare function Kbd(props: KbdProps): React.ReactElement;

export interface AvatarProps { name: string; tone?: Tone; size?: number; className?: string }
export declare function Avatar(props: AvatarProps): React.ReactElement;

export interface LabelChipProps { tone?: Tone; children: React.ReactNode; className?: string }
export declare function LabelChip(props: LabelChipProps): React.ReactElement;

export interface SidebarItemProps { label: string; icon?: IconName; tone?: Tone; count?: number; active?: boolean; shortcut?: string | string[]; onClick?: () => void }
export declare function SidebarItem(props: SidebarItemProps): React.ReactElement;

export interface Label { name: string; tone: Tone }
export interface MessageRowProps {
  sender: string; tone?: Tone; subject: string; snippet?: string; time: string;
  count?: number; unread?: boolean; starred?: boolean; attachments?: number; labels?: Label[];
  cursor?: boolean; checked?: boolean; onClick?: () => void;
}
export declare function MessageRow(props: MessageRowProps): React.ReactElement;

export interface FileRef { id: string; name: string; type: FileType; size: string; version?: number }
export interface MessageCardProps {
  id?: string; sender: string; tone?: Tone; to?: string; time: string; body: string; snippet?: string;
  attachments?: FileRef[]; collapsed?: boolean; flash?: boolean;
  onToggle?: () => void; onAttachment?: (file: FileRef) => void;
}
export declare function MessageCard(props: MessageCardProps): React.ReactElement;

export interface Attachment extends FileRef { sender: string; senderTone?: Tone; date: string; day: string; messageId: string }
export interface AttachmentItemProps extends Partial<Attachment> {
  name: string; type: FileType; size: string; sender: string; date: string;
  active?: boolean; onClick?: () => void; onJump?: () => void; onPreview?: () => void;
}
export declare function AttachmentItem(props: AttachmentItemProps): React.ReactElement;

export interface AttachmentRailProps {
  /** Every attachment in the thread, in thread order. */
  attachments: Attachment[];
  activeId?: string;
  order?: 'newest' | 'oldest';
  onJump?: (a: Attachment) => void;
  onPreview?: (a: Attachment) => void;
  className?: string;
}
export declare function AttachmentRail(props: AttachmentRailProps): React.ReactElement;

export interface ThreadMessage extends MessageCardProps { id: string; day: string; expanded?: boolean }
export interface ThreadViewProps { subject: string; labels?: Label[]; messages: ThreadMessage[]; height?: number; activeAttachment?: string }
export declare function ThreadView(props: ThreadViewProps): React.ReactElement;

export interface PaletteItem { group: string; label: string; icon?: IconName; tone?: Tone; shortcut?: string[]; hint?: string }
export interface CommandPaletteProps { items: PaletteItem[]; query?: string; placeholder?: string }
export declare function CommandPalette(props: CommandPaletteProps): React.ReactElement;

export interface ToastProps { children: React.ReactNode; icon?: IconName; action?: string; shortcut?: string | string[]; onAction?: () => void }
export declare function Toast(props: ToastProps): React.ReactElement;

declare global {
  interface Window {
    Kite: {
      Icon: typeof Icon; Button: typeof Button; Kbd: typeof Kbd; Avatar: typeof Avatar; LabelChip: typeof LabelChip;
      SidebarItem: typeof SidebarItem; MessageRow: typeof MessageRow; MessageCard: typeof MessageCard;
      AttachmentItem: typeof AttachmentItem; AttachmentRail: typeof AttachmentRail; ThreadView: typeof ThreadView;
      CommandPalette: typeof CommandPalette; Toast: typeof Toast;
    };
  }
}
