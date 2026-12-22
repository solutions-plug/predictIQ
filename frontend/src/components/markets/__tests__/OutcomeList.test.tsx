import React from 'react';
import { render, screen } from '@testing-library/react';
import { OutcomeList, type MarketOutcome } from '../OutcomeList';

function outcomes(count: number): MarketOutcome[] {
  return Array.from({ length: count }, (_, i) => ({
    id: `o${i + 1}`,
    label: `Outcome ${i + 1}`,
    odds: 1 / count,
  }));
}

describe('OutcomeList', () => {
  describe('empty state', () => {
    it('renders the empty message and no list for an empty array', () => {
      render(<OutcomeList outcomes={[]} />);
      expect(screen.getByText('No outcomes available')).toHaveClass('outcome-list--empty');
      expect(screen.queryByRole('list')).not.toBeInTheDocument();
    });

    it('treats missing outcomes as empty', () => {
      render(<OutcomeList outcomes={undefined as unknown as MarketOutcome[]} />);
      expect(screen.getByText('No outcomes available')).toBeInTheDocument();
    });
  });

  describe('populated state', () => {
    it('renders one item per outcome with its label', () => {
      render(<OutcomeList outcomes={outcomes(3)} />);
      const list = screen.getByRole('list', { name: 'Market outcomes (3)' });
      expect(list.querySelectorAll('li')).toHaveLength(3);
      expect(screen.getByText('Outcome 2')).toBeInTheDocument();
    });

    it('labels the list with the outcome count', () => {
      render(<OutcomeList outcomes={outcomes(5)} />);
      expect(screen.getByRole('list', { name: 'Market outcomes (5)' })).toBeInTheDocument();
    });

    it.each([
      [0.5, '50.0%'],
      [0.123, '12.3%'],
      [0.1236, '12.4%'],
      [1, '100.0%'],
      [0, '0.0%'],
    ])('formats odds %p as %s', (odds, expected) => {
      render(<OutcomeList outcomes={[{ id: 'a', label: 'A', odds }]} />);
      expect(screen.getByText(expected)).toHaveClass('outcome-list__odds');
    });
  });

  describe('scroll threshold', () => {
    const scrollable = (count: number, threshold?: number) => {
      render(<OutcomeList outcomes={outcomes(count)} scrollThreshold={threshold} />);
      return screen
        .getByRole('list', { name: `Market outcomes (${count})` })
        .classList.contains('outcome-list--scrollable');
    };

    it('is not scrollable at the default threshold of six', () => {
      expect(scrollable(6)).toBe(false);
    });

    it('becomes scrollable one above the default threshold', () => {
      expect(scrollable(7)).toBe(true);
    });

    it('is not scrollable at an overridden threshold', () => {
      expect(scrollable(3, 3)).toBe(false);
    });

    it('becomes scrollable one above an overridden threshold', () => {
      expect(scrollable(4, 3)).toBe(true);
    });

    it('honours a threshold larger than the default', () => {
      expect(scrollable(7, 10)).toBe(false);
    });
  });
});
