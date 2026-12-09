import { createContext, useCallback, useContext, useState, type ReactNode } from 'react';
import s from './Toast.module.css';

type Toast = { id: number; text: string; tone: 'info' | 'error' };
const Ctx = createContext<((text: string, tone?: Toast['tone']) => void) | null>(null);
let next = 1;

/** Short notices, read out by screen readers (role=status), gone after 5 seconds. */
export function ToastProvider({ children, timeout = 5000 }: { children: ReactNode; timeout?: number }) {
  const [toasts, setToasts] = useState<Toast[]>([]);
  const show = useCallback((text: string, tone: Toast['tone'] = 'info') => {
    const id = next++;
    setToasts((t) => [...t, { id, text, tone }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), timeout);
  }, [timeout]);
  return (
    <Ctx.Provider value={show}>
      {children}
      <div className={s.stack} role="status" aria-live="polite">
        {toasts.map((t) => <div key={t.id} className={`${s.toast} ${t.tone === 'error' ? s.error : ''}`}>{t.text}</div>)}
      </div>
    </Ctx.Provider>
  );
}

export function useToast() {
  const show = useContext(Ctx);
  if (!show) throw new Error('useToast outside ToastProvider');
  return show;
}
