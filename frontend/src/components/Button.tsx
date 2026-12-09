import type { ButtonHTMLAttributes } from 'react';
import s from './Button.module.css';

type Props = ButtonHTMLAttributes<HTMLButtonElement> & {
  variant?: 'default' | 'primary' | 'ghost' | 'danger';
  size?: 'md' | 'sm';
  /** Icon-only buttons must name themselves (SPEC §3: every icon-only button needs an aria-label). */
  icon?: boolean;
};

export function Button({ variant = 'default', size = 'md', icon, className, type = 'button', ...rest }: Props) {
  if (icon && !rest['aria-label']) throw new Error('An icon-only Button needs an aria-label');
  const cls = [s.btn, s[variant], size === 'sm' && s.sm, icon && s.icon, className].filter(Boolean).join(' ');
  return <button type={type} className={cls} {...rest} />;
}
