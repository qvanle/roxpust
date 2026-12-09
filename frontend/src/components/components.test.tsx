import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { Avatar, initials } from './Avatar';
import { Button } from './Button';
import { Dialog } from './Dialog';
import { Drawer } from './Drawer';
import { Menu } from './Menu';
import { Pill } from './Pill';
import { Table } from './Table';
import { ToastProvider, useToast } from './Toast';

describe('Button', () => {
  it('defaults to type=button and requires a label when icon-only', () => {
    render(<Button>Save</Button>);
    expect(screen.getByRole('button', { name: 'Save' })).toHaveAttribute('type', 'button');
    expect(() => render(<Button icon>×</Button>)).toThrow(/aria-label/);
  });
});

describe('Pill', () => {
  it('shows a word, not colour alone', () => {
    render(<Pill tone="green">Done</Pill>);
    expect(screen.getByText('Done')).toBeInTheDocument();
  });
});

describe('Avatar', () => {
  it('shows initials and names the person for screen readers', () => {
    expect(initials('Mai Member')).toBe('MM');
    expect(initials('Lan')).toBe('LA');
    render(<Avatar name="Mai Member" />);
    expect(screen.getByText('Mai Member')).toHaveClass('sr-only');
  });
});

describe('Dialog', () => {
  it('opens with focus inside and closes on Escape', async () => {
    const onClose = vi.fn();
    render(<Dialog open title="Rename" onClose={onClose}><input aria-label="Name" /></Dialog>);
    expect(screen.getByRole('dialog', { name: 'Rename' })).toBeInTheDocument();
    expect(screen.getByLabelText('Name')).toHaveFocus();
    await userEvent.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalled();
  });
});

describe('Drawer', () => {
  it('has a labelled close button', async () => {
    const onClose = vi.fn();
    render(<Drawer open title="Details" onClose={onClose}>body</Drawer>);
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(onClose).toHaveBeenCalled();
  });
});

describe('Menu', () => {
  it('opens, moves with arrow keys and runs the chosen item', async () => {
    const signOut = vi.fn();
    render(<Menu label="Account" trigger="QV" items={[{ label: 'Profile', onSelect: () => {} }, { label: 'Sign out', onSelect: signOut }]} />);
    await userEvent.click(screen.getByRole('button', { name: 'Account' }));
    expect(screen.getByRole('menuitem', { name: 'Profile' })).toHaveFocus();
    await userEvent.keyboard('{ArrowDown}{Enter}');
    expect(signOut).toHaveBeenCalled();
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('groups items under headings and separators, skips them with the arrows, and toggles a check item in place', async () => {
    function Doc() {
      const [subs, setSubs] = useState(false);
      return <Menu label="More actions" trigger="⋯" items={[
        { kind: 'heading', label: 'Export' },
        { label: 'PDF', onSelect: () => {} },
        { kind: 'check', label: 'Include sub-docs', checked: subs, onToggle: () => setSubs((v) => !v) },
        { kind: 'separator' },
        { label: 'Delete…', danger: true, onSelect: () => {} },
      ]} />;
    }
    render(<Doc />);
    await userEvent.click(screen.getByRole('button', { name: 'More actions' }));
    expect(screen.getByRole('menuitem', { name: 'PDF' })).toHaveFocus();
    expect(screen.getByRole('separator')).toBeInTheDocument();
    await userEvent.keyboard('{ArrowDown}');
    const box = screen.getByRole('menuitemcheckbox', { name: 'Include sub-docs' });
    expect(box).toHaveFocus();
    expect(box).toHaveAttribute('aria-checked', 'false');
    await userEvent.keyboard('{Enter}');
    expect(screen.getByRole('menuitemcheckbox', { name: 'Include sub-docs' })).toHaveAttribute('aria-checked', 'true');
    await userEvent.keyboard('{ArrowDown}');
    expect(screen.getByRole('menuitem', { name: 'Delete…' })).toHaveFocus();
    await userEvent.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'More actions' })).toHaveFocus();
  });
});

describe('Table', () => {
  it('renders rows, or an empty message', () => {
    const cols = [{ key: 'k', header: 'Key', cell: (r: { k: string }) => r.k }];
    const { rerender } = render(<Table columns={cols} rows={[{ k: 'alpha' }]} rowKey={(r) => r.k} />);
    expect(screen.getByRole('columnheader', { name: 'Key' })).toBeInTheDocument();
    expect(screen.getByText('alpha')).toBeInTheDocument();
    rerender(<Table columns={cols} rows={[]} rowKey={(r) => r.k} empty="No projects" />);
    expect(screen.getByText('No projects')).toBeInTheDocument();
  });
});

describe('Toast', () => {
  it('announces and then disappears', async () => {
    vi.useFakeTimers();
    function Trigger() {
      const show = useToast();
      const [, set] = useState(0);
      return <button onClick={() => { show('Saved'); set(1); }}>go</button>;
    }
    render(<ToastProvider timeout={1000}><Trigger /></ToastProvider>);
    act(() => screen.getByText('go').click());
    expect(screen.getByRole('status')).toHaveTextContent('Saved');
    act(() => vi.advanceTimersByTime(1100));
    expect(screen.getByRole('status')).not.toHaveTextContent('Saved');
    vi.useRealTimers();
  });
});
