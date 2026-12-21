import * as React from 'react';
import { cn } from '@/lib/utils';

export const Input = React.forwardRef<HTMLInputElement, React.InputHTMLAttributes<HTMLInputElement>>(
  ({ className, type = 'text', ...props }, ref) => (
    <input
      ref={ref}
      type={type}
      className={cn(
        'flex min-h-10 w-full min-w-0 rounded-[var(--radius-lg)] border border-[var(--edge)] bg-transparent px-3 py-2 text-sm text-[var(--ink)] placeholder:text-[var(--muted-fg)] disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--primary)]',
        className
      )}
      {...props}
    />
  )
);
Input.displayName = 'Input';

export const Textarea = React.forwardRef<
  HTMLTextAreaElement,
  React.TextareaHTMLAttributes<HTMLTextAreaElement>
>(({ className, ...props }, ref) => (
  <textarea
    ref={ref}
    className={cn(
      'flex w-full min-w-0 resize-none rounded-[var(--radius-lg)] border border-[var(--edge)] bg-transparent px-3 py-2 text-sm text-[var(--ink)] placeholder:text-[var(--muted-fg)] disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--primary)]',
      className
    )}
    {...props}
  />
));
Textarea.displayName = 'Textarea';
