'use client';

import { cn } from '@/lib/utils';

/** One-tap USDC top-up amounts shown above the amount field. */
export const CARD_TOP_UP_PRESETS: readonly number[] = [25, 50, 100];

export interface CardTopUpPresetsProps {
  /** Current raw text of the amount field, used to mark the matching chip. */
  amount: string;
  /** Same callback as `CardTopUpModal`'s amount field: receives the raw text. */
  onAmountChange: (raw: string) => void;
  /** When the card is frozen every chip is disabled. */
  frozen?: boolean;
  /** Override the preset amounts (USDC). */
  presets?: readonly number[];
  className?: string;
}

/**
 * CARD-62: a row of preset chips that fill the top-up amount field.
 *
 * Purely presentational: it only calls `onAmountChange`, never the API.
 */
export function CardTopUpPresets({
  amount,
  onAmountChange,
  frozen = false,
  presets = CARD_TOP_UP_PRESETS,
  className,
}: CardTopUpPresetsProps) {
  const current = Number(amount.trim());

  return (
    <div
      role="group"
      aria-label="Top-up amount presets"
      data-testid="card-top-up-presets"
      className={cn('flex flex-wrap gap-2', className)}
    >
      {presets.map((preset) => {
        const selected = amount.trim() !== '' && current === preset;
        return (
          <button
            key={preset}
            type="button"
            data-testid={`card-top-up-preset-${preset}`}
            aria-pressed={selected}
            disabled={frozen}
            onClick={() => {
              if (frozen) return;
              onAmountChange(String(preset));
            }}
            className={cn(
              'rounded-full border px-3 py-1 text-sm font-medium transition-colors disabled:cursor-not-allowed disabled:opacity-50',
              selected
                ? 'border-primary bg-primary text-primary-foreground'
                : 'border-border hover:bg-muted',
            )}
          >
            {preset} USDC
          </button>
        );
      })}
    </div>
  );
}
