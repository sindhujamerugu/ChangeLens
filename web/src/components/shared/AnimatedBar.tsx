import { cn } from "@/lib/utils";

interface AnimatedBarProps {
  value: number;
  tone?: "indigo" | "teal" | "emerald" | "amber" | "orange" | "red" | "slate";
  height?: "sm" | "md";
  delayMs?: number;
  label?: string;
  className?: string;
}

const BAR_FILLS: Record<NonNullable<AnimatedBarProps["tone"]>, string> = {
  indigo: "from-[#3730a3] to-[#7c3aed]",
  teal: "from-[#0d9488] to-[#0891b2]",
  emerald: "from-emerald-500 to-teal-500",
  amber: "from-amber-400 to-amber-500",
  orange: "from-orange-400 to-orange-600",
  red: "from-rose-500 to-red-600",
  slate: "from-slate-300 to-slate-400",
};

export function AnimatedBar({
  value,
  tone = "indigo",
  height = "md",
  delayMs = 0,
  label,
  className,
}: AnimatedBarProps) {
  const clamped = Math.max(0, Math.min(100, value));
  return (
    <div
      className={cn(
        "w-full overflow-hidden rounded-full bg-indigo-950/[0.06]",
        height === "sm" ? "h-1.5" : "h-2.5",
        className,
      )}
      role="progressbar"
      aria-valuenow={clamped}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-label={label}
    >
      <div
        className={cn(
          "cl-bar-fill h-full rounded-full bg-gradient-to-r",
          BAR_FILLS[tone],
        )}
        style={{
          width: `${clamped}%`,
          animationDelay: `${delayMs}ms`,
        }}
      />
    </div>
  );
}
