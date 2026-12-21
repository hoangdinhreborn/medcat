import { LogOut } from 'lucide-react';
import { Button } from '@/components/ui/button';

export function AdminHeader({ onSignOut }: { onSignOut: () => void }) {
  return (
    <header className="bg-[var(--paper)]">
      <div className="mx-auto flex min-h-16 w-full max-w-[1120px] items-center justify-between gap-4 px-6 py-2">
        <div className="flex items-center gap-2.5 leading-tight">
          <span
            aria-hidden="true"
            className="grid size-8 shrink-0 place-items-center rounded-[var(--radius-md)] bg-[var(--primary)] font-bold text-[var(--primary-ink)]"
          >
            M
          </span>
          <div className="flex items-baseline gap-2">
            <strong className="text-[19px] tracking-tight text-[var(--ink)]">MedCat</strong>
            <span className="text-xs font-medium text-[var(--muted-fg)]">Quản trị</span>
          </div>
        </div>
        <Button variant="ghost" type="button" onClick={onSignOut}>
          <LogOut aria-hidden="true" />
          Đăng xuất
        </Button>
      </div>
    </header>
  );
}
