/** The shared components of the app: shadcn/ui copied as source and restyled with the tokens. */

export {
  AVATAR_SIZES,
  type AvatarSize,
  Monogram,
  type MonogramProps,
  PerspectiveAvatar,
  type PerspectiveAvatarProps,
  type PerspectiveCharacterMotion,
  type PerspectiveCharacterProps,
  PerspectiveCharacterProvider,
} from "./avatar.tsx";
export {
  Breadcrumb,
  type BreadcrumbItem,
  type BreadcrumbLinkProps,
  type BreadcrumbProps,
} from "./breadcrumb.tsx";
export {
  BUTTON_VARIANTS,
  Button,
  type ButtonProps,
  type ButtonVariant,
  ConfirmScope,
  IconButton,
  type IconButtonProps,
} from "./button.tsx";
export { useChangeFlash } from "./change-flash.ts";
export {
  AnswerOption,
  type AnswerOptionProps,
  Bubble,
  type BubbleProps,
  ProposalCard,
  type ProposalCardProps,
  type ProposalState,
  QuickReply,
  type QuickReplyProps,
  TokenBudget,
  type TokenBudgetProps,
} from "./chat.tsx";
export { Checkbox, type CheckboxProps } from "./checkbox.tsx";
export { CodeBlock, type CodeBlockProps } from "./code-block.tsx";
export { CodeSnippet, type CodeSnippetProps } from "./code-snippet.tsx";
export {
  CellValue,
  type ColumnPriority,
  DataTable,
  type DataTableColumn,
  type DataTableProps,
  type DataTableSort,
  type SortDirection,
  type TableBreakpoint,
} from "./data-table.tsx";
export {
  type DateRange,
  DateRangePicker,
  type DateRangePickerProps,
  type DateRangePreset,
  DEFAULT_DATE_PRESETS,
  formatDateRange,
} from "./date-range-picker.tsx";
export {
  Dialog,
  DialogClose,
  DialogContent,
  type DialogContentProps,
  DialogFooter,
  DialogTrigger,
} from "./dialog.tsx";
export { Disclosure, type DisclosureProps } from "./disclosure.tsx";
export {
  EmptyState,
  type EmptyStateProps,
  FieldError,
  type FieldErrorProps,
  FieldHint,
  type FieldHintProps,
  InlineCode,
  type InlineCodeProps,
  InlineWarning,
  type InlineWarningProps,
  Notice,
  type NoticeProps,
  type NoticeTone,
} from "./feedback.tsx";
export { PageTitle, SectionHeading } from "./headings.tsx";
export { Input, type InputProps, Textarea, type TextareaProps } from "./input.tsx";
export { IssueLink, type IssueLinkProps } from "./issue-link.tsx";
export { Kbd, type KbdProps } from "./kbd.tsx";
export {
  Burner,
  BurnerCard,
  type BurnerCardProps,
  type BurnerProps,
  OrderUp,
  type OrderUpProps,
  PassLamp,
  type PassLampProps,
  perspectiveInk,
  Rail,
  type RailProps,
  RailTicket,
  type RailTicketProps,
  TicketLog,
  type TicketLogEntry,
  type TicketLogProps,
  TicketPaper,
  type TicketPaperProps,
  useArrivals,
} from "./kitchen.tsx";
export {
  billingLabel,
  checkStateLabel,
  ciLabel,
  criterionLabel,
  dayLabel,
  formatAbsoluteTime,
  formatClockTime,
  formatCost,
  formatCount,
  formatDay,
  formatDuration,
  formatRelativeTime,
  formatTokens,
  type GithubProblem,
  githubProblem,
  type Instant,
  issueStatus,
  issueStatusLabel,
  type Labeled,
  MISSING,
  mergeabilityLabel,
  mergeLabel,
  problemKindLabel,
  prStateLabel,
  pullRequests,
  refusalReasonLabel,
  reviewLabel,
  runStatus,
  stationCharacterState,
  stationName,
  stationStateLabel,
  stationStatus,
  type TimeFormatOptions,
  verdictLabel,
} from "./labels.ts";
export {
  Page,
  type PageAlign,
  type PageAsideBelow,
  type PageAsideFrom,
  PageHeader,
  type PageHeaderProps,
  type PageProps,
  type PageWidth,
  Section,
  type SectionProps,
  Toolbar,
  type ToolbarProps,
} from "./layout.tsx";
export type { LinkRenderProps, RenderLink } from "./lib/link.tsx";
export { CONTROL_SIZES, type ControlSize } from "./lib/size.ts";
export { safeHttpsUrl } from "./lib/url.ts";
export {
  List,
  type ListColumn,
  ListColumns,
  type ListColumnsProps,
  ListGroup,
  type ListGroupProps,
  type ListProps,
  ListRow,
  type ListRowProps,
  ListSkeleton,
  type ListSkeletonProps,
} from "./list.tsx";
export { Menu, type MenuItem, type MenuProps } from "./menu.tsx";
export { OutsideLink, type OutsideLinkProps } from "./outside-link.tsx";
export { PathText, type PathTextProps } from "./path-text.tsx";
export { PerspectivesRow, type PerspectivesRowProps } from "./perspectives-row.tsx";
export {
  type DeltaTone,
  KeyValue,
  type KeyValueItem,
  type KeyValueProps,
  StatCard,
  type StatCardProps,
  Timeline,
  type TimelineItem,
  type TimelineProps,
} from "./records.tsx";
export { ScrollArea } from "./scroll-area.tsx";
export { SearchInput, type SearchInputProps } from "./search-input.tsx";
export {
  SegmentedControl,
  type SegmentedControlProps,
  type SegmentedOption,
} from "./segmented-control.tsx";
export { Select, type SelectOption, type SelectProps } from "./select.tsx";
export {
  Sheet,
  type SheetProps,
  SheetTrigger,
  SidePanel,
  type SidePanelProps,
} from "./sheet.tsx";
export {
  StatusBadge,
  type StatusBadgeProps,
  StatusDot,
  type StatusDotProps,
  StatusPill,
  type StatusPillProps,
} from "./status.tsx";
export { Step, type StepProps, Steps, type StepsProps } from "./steps.tsx";
export {
  Card,
  type CardPadding,
  type CardProps,
  type CardVariant,
  CHIP_TONES,
  Chip,
  type ChipProps,
  type ChipTone,
  Skeleton,
  TAG_TONES,
  Tag,
  type TagProps,
  type TagTone,
} from "./surface.tsx";
export {
  Tabs,
  TabsContent,
  TabsList,
  type TabsListProps,
  TabsTrigger,
  type TabsVariant,
} from "./tabs.tsx";
export {
  DaySeparator,
  type DaySeparatorProps,
  HOVER_GROUP,
  HoverTime,
  type HoverTimeProps,
} from "./thread.tsx";
export { Timestamp, type TimestampFormat, type TimestampProps } from "./timestamp.tsx";
export {
  type ToastMessage,
  ToastProvider,
  type ToastProviderProps,
  useToast,
} from "./toast.tsx";
export { Tooltip, type TooltipProps, TooltipProvider } from "./tooltip.tsx";
