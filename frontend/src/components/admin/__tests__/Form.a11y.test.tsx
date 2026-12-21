import React from 'react';
import { render, screen } from '@testing-library/react';
import { Form, FormField, Input, Textarea } from '../Form';

/**
 * Issue #1999: the hint/error association relies on string ids derived from the
 * `id` prop in two places (FormField and the control). These tests render both
 * together so a change to only one side of the id scheme fails.
 */
describe.each([
  ['Input', Input],
  ['Textarea', Textarea],
] as const)('%s inside FormField', (_name, Component) => {
  const Control = Component as React.ElementType;

  const renderField = (props: { hint?: string; error?: string } = {}) =>
    render(
      <Form aria-label="Create market">
        <FormField id="title" label="Title" {...props}>
          <Control id="title" error={props.error} />
        </FormField>
      </Form>
    );

  it('references the rendered error element when an error is passed', () => {
    renderField({ error: 'Title is required' });

    const control = screen.getByRole('textbox', { name: 'Title' });
    const alert = screen.getByRole('alert');

    expect(control).toHaveAttribute('aria-invalid', 'true');
    expect(control).toHaveAttribute('aria-describedby', 'title-error');
    expect(alert).toHaveAttribute('id', 'title-error');
    expect(control).toHaveAccessibleDescription('Title is required');
  });

  it('emits no aria-describedby and no alert without an error', () => {
    renderField({ hint: 'Keep it short' });

    const control = screen.getByRole('textbox', { name: 'Title' });
    expect(control).toHaveAttribute('aria-invalid', 'false');
    expect(control).not.toHaveAttribute('aria-describedby');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('can be described by both the hint and the error through their ids', () => {
    render(
      <FormField id="title" label="Title" hint="Keep it short" error="Too long">
        <Control id="title" error="Too long" aria-describedby="title-hint title-error" />
      </FormField>
    );

    expect(screen.getByText('Keep it short')).toHaveAttribute('id', 'title-hint');
    expect(screen.getByRole('alert')).toHaveAttribute('id', 'title-error');
    expect(screen.getByRole('textbox', { name: 'Title' })).toHaveAccessibleDescription(
      'Keep it short Too long'
    );
  });

  it('does not emit a dangling reference when no id is given', () => {
    render(<Control aria-label="Title" error="Too long" />);

    const control = screen.getByRole('textbox', { name: 'Title' });
    expect(control).toHaveAttribute('aria-invalid', 'true');
    expect(control).not.toHaveAttribute('aria-describedby');
  });
});
