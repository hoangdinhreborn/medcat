import * as React from 'react';
import { Slot } from '@radix-ui/react-slot';
import { cva, type VariantProps } from 'class-variance-authority';
import { cn } from '@/lib/utils';

const buttonVariants = cva(
  'inline-flex items-center justify-center gap-2 whitespace-nowrap rounded-[var(--radius-lg)] text-sm font-semibold transition-colors cursor-pointer disabled:pointer-events-none disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--primary)] [&_svg]:shrink-0 [&_svg]:size-4',
  {
    variants: {
      variant: {
        default: 'bg-[var(--primary)] text-[var(--primary-ink)] hover:bg-[var(--primary-hover)]',
        outline: 'border border-[var(--edge)] bg-transparent text-[var(--ink)] hover:border-[var(--primary)] hover:text-[var(--primary-hover)]',
        ghost: 'bg-transparent text-[var(--ink)] hover:bg-[var(--canvas)]',
        destructiveGhost: 'bg-transparent text-[var(--danger)] hover:bg-[var(--danger-bg)]',
      },
      size: {
        default: 'min-h-10 px-3 py-1.5',
        sm: 'min-h-8 px-2.5 text-xs',
        icon: 'size-9 p-0 shrink-0',
      },
    },
    defaultVariants: {
      variant: 'default',
      size: 'default',
    },
  }
);

export interface ButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement>,
    VariantProps<typeof buttonVariants> {
  asChild?: boolean;
}

export const Button = React.forwardRef<HTMLButtonElement, ButtonProps>(
  ({ className, variant, size, asChild = false, ...props }, ref) => {
    const Comp = asChild ? Slot : 'button';
    return (
      <Comp
        ref={ref}
        className={cn(buttonVariants({ variant, size, className }))}
        {...props}
      />
    );
  }
);
Button.displayName = 'Button';
