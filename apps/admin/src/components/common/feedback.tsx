import * as React from 'react';
import { cn } from '@/lib/utils';

export function Feedback({
  message,
  tone = 'neutral',
  className,
}: {
  message: string;
  tone?: 'neutral' | 'error';
  className?: string;
}) {
  if (!message) return null;
  return (
    <p
      role={tone === 'error' ? 'alert' : 'status'}
      aria-live="polite"
      className={cn(
        'rounded-[var(--radius-md)] px-3 py-2 text-sm break-words',
        tone === 'error'
          ? 'bg-[var(--danger-bg)] text-[var(--danger)]'
          : 'bg-[var(--canvas)] text-[var(--ink)]',
        className
      )}
    >
      {message}
    </p>
  );
}
