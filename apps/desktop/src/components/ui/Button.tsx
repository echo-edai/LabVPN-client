import { Loader2 } from "lucide-react";
import type { ButtonHTMLAttributes, ReactNode, Ref } from "react";

import { cn } from "@/lib/cn";

type Variant = "primary" | "secondary" | "ghost" | "danger" | "success";
type Size = "sm" | "md" | "lg";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  ref?: Ref<HTMLButtonElement>;
  variant?: Variant;
  size?: Size;
  loading?: boolean;
  icon?: ReactNode;
  block?: boolean;
}

const variants: Record<Variant, string> = {
  primary:
    "text-[var(--brand-ink)] bg-[var(--brand)] hover:bg-[var(--brand-strong)] shadow-sm active:brightness-95",
  secondary:
    "border border-line bg-[var(--bg-elev)]/80 text-ink hover:bg-[var(--bg-elev)] hover:border-line-strong",
  ghost: "text-ink-soft hover:text-ink hover:bg-card",
  danger: "text-[color:var(--status-ink,white)] bg-[var(--err)] hover:brightness-110 shadow-sm",
  success: "text-[color:var(--status-ink,white)] bg-[var(--ok)] hover:brightness-110 shadow-sm",
};

const sizes: Record<Size, string> = {
  sm: "min-h-8 px-3 py-1 text-[13px] rounded-lg gap-1.5",
  md: "min-h-10 py-2 px-4 text-[13px] rounded-xl gap-2",
  lg: "min-h-12 py-2 px-7 text-[16px] rounded-xl gap-2",
};

export function Button({
  variant = "secondary",
  size = "md",
  loading = false,
  icon,
  block = false,
  className,
  children,
  disabled,
  ...rest
}: ButtonProps) {
  return (
    <button
      className={cn(
        "inline-flex select-none items-center justify-center break-keep font-medium [overflow-wrap:break-word] transition-all duration-150 disabled:cursor-not-allowed disabled:opacity-50",
        variants[variant],
        sizes[size],
        block && "w-full",
        className,
      )}
      type="button"
      aria-busy={loading}
      disabled={disabled || loading}
      {...rest}
    >
      {loading ? <Loader2 size={size === "sm" ? 13 : 15} className="animate-spin" /> : icon}
      {children}
    </button>
  );
}

export interface IconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  label: string;
  children: ReactNode;
}

export function IconButton({ label, children, className, ...rest }: IconButtonProps) {
  return (
    <button
      aria-label={label}
      title={label}
      className={cn(
        "inline-flex h-8 w-8 items-center justify-center rounded-lg border border-line bg-card text-ink-soft transition hover:border-line-strong hover:text-ink",
        className,
      )}
      {...rest}
    >
      {children}
    </button>
  );
}
