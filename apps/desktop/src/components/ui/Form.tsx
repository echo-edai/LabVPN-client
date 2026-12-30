import { Eye, EyeOff } from "lucide-react";
import {
  type Ref,
  useId,
  useState,
  type InputHTMLAttributes,
  type ReactNode,
  type SelectHTMLAttributes,
  type TextareaHTMLAttributes,
} from "react";

import { cn } from "@/lib/cn";
import { useAppStore } from "@/stores/app";

export interface FieldProps {
  label?: ReactNode;
  hint?: ReactNode;
  error?: ReactNode;
  required?: boolean;
  optional?: boolean;
  optionalLabel?: string;
  children: ReactNode;
  className?: string;
}

export function Field({ label, hint, error, required, optional, optionalLabel, children, className }: FieldProps) {
  const t = useAppStore((state) => state.t);
  return (
    <label className={cn("block", className)}>
      {label ? (
        <span className="label flex items-center gap-1.5">
          {label}
          {required ? <span className="text-err">*</span> : null}
          {optional ? <span className="font-normal text-ink-muted">({optionalLabel ?? t("common.optional")})</span> : null}
        </span>
      ) : null}
      {children}
      {error ? <span className="mt-1 block text-[13px] text-err">{error}</span> : null}
      {!error && hint ? <span className="hint mt-1 block">{hint}</span> : null}
    </label>
  );
}

export interface TextInputProps extends InputHTMLAttributes<HTMLInputElement> {
  invalid?: boolean;
}

export function TextInput({ className, invalid, ...rest }: TextInputProps) {
  return <input className={cn("input", invalid && "border-err focus:border-err", className)} {...rest} />;
}

export function PasswordInput({ className, invalid, ...rest }: TextInputProps) {
  const [visible, setVisible] = useState(false);
  const t = useAppStore((state) => state.t);
  return (
    <div className="relative">
      <input
        type={visible ? "text" : "password"}
        className={cn("input pr-10", invalid && "border-err focus:border-err", className)}
        autoComplete="off"
        {...rest}
      />
      <button
        type="button"
        aria-label={visible ? t("common.hidePassword") : t("common.showPassword")}
        onClick={() => setVisible((value) => !value)}
        className="absolute right-2 top-1/2 -translate-y-1/2 rounded-md p-1.5 text-ink-muted transition hover:bg-card hover:text-ink"
      >
        {visible ? <EyeOff size={14} /> : <Eye size={14} />}
      </button>
    </div>
  );
}

export function Textarea({ className, ...rest }: TextareaHTMLAttributes<HTMLTextAreaElement> & { ref?: Ref<HTMLTextAreaElement> }) {
  return <textarea className={cn("input min-h-24 resize-y font-mono text-[13px] leading-5", className)} {...rest} />;
}

export interface SelectOption {
  value: string;
  label: string;
}

export interface SelectProps extends SelectHTMLAttributes<HTMLSelectElement> {
  options: SelectOption[];
}

export function Select({ options, className, ...rest }: SelectProps) {
  return (
    <select className={cn("input pr-3", className)} {...rest}>
      {options.map((option) => (
        <option key={option.value} value={option.value} className="bg-[var(--bg-elev)] text-ink">
          {option.label}
        </option>
      ))}
    </select>
  );
}

export function Switch({
  checked,
  onChange,
  disabled,
  label,
  description,
}: {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  label?: ReactNode;
  description?: ReactNode;
}) {
  const id = useId();
  return (
    <div className="flex items-start justify-between gap-4">
      {label || description ? (
        <div className="min-w-0">
          {label ? (
            <div id={`${id}-label`} className="text-[13px] font-medium text-ink">
              {label}
            </div>
          ) : null}
          {description ? (
            <div id={`${id}-description`} className="hint mt-0.5">
              {description}
            </div>
          ) : null}
        </div>
      ) : null}
      <button
        type="button"
        role="switch"
        aria-checked={checked}
        aria-labelledby={label ? `${id}-label` : undefined}
        aria-describedby={description ? `${id}-description` : undefined}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        className={cn(
          "relative h-6 w-10 shrink-0 rounded-full border transition-colors duration-200",
          checked
            ? "border-transparent bg-[var(--brand)]"
            : "border-line bg-[var(--bg-elev)]",
          disabled && "cursor-not-allowed opacity-50",
        )}
      >
        <span
          className={cn(
            "absolute top-0.5 h-[18px] w-[18px] rounded-full bg-white shadow transition-all duration-200",
            checked ? "left-[20px]" : "left-0.5",
          )}
        />
      </button>
    </div>
  );
}

export interface SegmentedOption<T extends string> {
  value: T;
  label: ReactNode;
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  className,
  size = "md",
}: {
  value: T;
  options: SegmentedOption<T>[];
  onChange: (value: T) => void;
  className?: string;
  size?: "sm" | "md";
}) {
  return (
    <div className={cn("inline-flex rounded-xl border border-line bg-[var(--bg-elev)]/60 p-0.5", className)}>
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={value === option.value}
          onClick={() => onChange(option.value)}
          className={cn(
            "rounded-[10px] font-medium transition-all",
            size === "sm" ? "px-2.5 py-1 text-[13px]" : "px-3 py-1.5 text-xs",
            value === option.value
              ? "border border-line-strong bg-brand-soft text-ink shadow-sm"
              : "border border-transparent text-ink-muted hover:text-ink",
          )}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}
