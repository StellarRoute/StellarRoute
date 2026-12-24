"use client";

import { useEffect, useState } from "react";

interface DeadlineSettingsProps {
  deadlineMinutes: number;
  onChange: (minutes: number) => void;
  minMinutes?: number;
  maxMinutes?: number;
}

const DEFAULT_MIN_MINUTES = 1;
const DEFAULT_MAX_MINUTES = 60;

const INTEGER_PATTERN = /^\d+$/;

export default function DeadlineSettings({
  deadlineMinutes,
  onChange,
  minMinutes = DEFAULT_MIN_MINUTES,
  maxMinutes = DEFAULT_MAX_MINUTES,
}: DeadlineSettingsProps) {
  const [customValue, setCustomValue] = useState(String(deadlineMinutes));
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    setCustomValue(String(deadlineMinutes));
    setError(null);
  }, [deadlineMinutes]);

  const handleCustomChange = (raw: string) => {
    setCustomValue(raw);

    const trimmed = raw.trim();

    if (trimmed === "") {
      setError("Enter a deadline in minutes.");
      return;
    }

    if (!INTEGER_PATTERN.test(trimmed)) {
      setError("Deadline must be a whole number of minutes.");
      return;
    }

    const parsed = Number(trimmed);

    if (!Number.isSafeInteger(parsed) || parsed < minMinutes || parsed > maxMinutes) {
      setError(`Deadline must be between ${minMinutes} and ${maxMinutes} minutes.`);
      return;
    }

    setError(null);
    onChange(parsed);
  };

  const handleBlur = () => {
    if (error) {
      setCustomValue(String(deadlineMinutes));
      setError(null);
    }
  };

  return (
    <div className="space-y-2">
      <label htmlFor="custom-deadline" className="block text-sm font-medium">
        Custom deadline (minutes)
      </label>
      <input
        id="custom-deadline"
        type="text"
        inputMode="numeric"
        value={customValue}
        onChange={(e) => handleCustomChange(e.target.value)}
        onBlur={handleBlur}
        aria-invalid={error ? true : undefined}
        aria-describedby={error ? "custom-deadline-error" : undefined}
        className="w-full rounded border px-3 py-2 text-sm"
      />
      {error && (
        <p id="custom-deadline-error" role="alert" className="text-xs text-red-600">
          {error}
        </p>
      )}
    </div>
  );
}
