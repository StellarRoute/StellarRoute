import { describe, expect, it } from 'vitest';
import {
  buildExecutionTimelineSteps,
  PREVIEW_TIMELINE_UNAVAILABLE,
  STELLAR_NATIVE_TIMELINE_IDLE,
} from './execution-timeline';

describe('buildExecutionTimelineSteps', () => {
  it('returns the idle timeline for an executable Stellar-native swap', () => {
    const steps = buildExecutionTimelineSteps(true, true);

    expect(steps).toBe(STELLAR_NATIVE_TIMELINE_IDLE);
    expect(steps.map((s) => s.id)).toEqual([
      'stellar_swap',
      'burn',
      'attest',
      'mint',
    ]);
    expect(steps[0]).toMatchObject({
      id: 'stellar_swap',
      label: 'Stellar swap',
      status: 'pending',
    });
  });

  it('returns the preview-unavailable timeline when not executable', () => {
    const steps = buildExecutionTimelineSteps(false, false);

    expect(steps).toBe(PREVIEW_TIMELINE_UNAVAILABLE);
    expect(steps.every((s) => s.status === 'unavailable')).toBe(true);
  });

  it('returns preview-unavailable for executable non-native corridors (CCTP preview)', () => {
    // Cross-chain CCTP corridors are not Stellar-native executable in this builder.
    const steps = buildExecutionTimelineSteps(true, false);

    expect(steps).toBe(PREVIEW_TIMELINE_UNAVAILABLE);
  });

  it('covers each CCTP step with explicit unavailable/pending states', () => {
    const idle = buildExecutionTimelineSteps(true, true);
    const unavailable = buildExecutionTimelineSteps(false, false);

    const burnIdle = idle.find((s) => s.id === 'burn');
    const attestIdle = idle.find((s) => s.id === 'attest');
    const mintIdle = idle.find((s) => s.id === 'mint');

    expect(burnIdle).toMatchObject({
      label: 'Burn',
      status: 'unavailable',
      description: 'Not used for same-chain Stellar swaps.',
    });
    expect(attestIdle).toMatchObject({
      label: 'Attest',
      status: 'unavailable',
      description: 'Not used for same-chain Stellar swaps.',
    });
    expect(mintIdle).toMatchObject({
      label: 'Mint',
      status: 'unavailable',
      description: 'Not used for same-chain Stellar swaps.',
    });

    // Preview timeline exposes the same CCTP steps as unavailable.
    expect(unavailable.find((s) => s.id === 'burn')).toMatchObject({
      label: 'Burn',
      status: 'unavailable',
    });
    expect(unavailable.find((s) => s.id === 'attest')).toMatchObject({
      label: 'Attest',
      status: 'unavailable',
    });
    expect(unavailable.find((s) => s.id === 'mint')).toMatchObject({
      label: 'Mint',
      status: 'unavailable',
    });
  });

  it('keeps step labels finality-agnostic (no Fast/Standard coupling)', () => {
    // buildExecutionTimelineSteps has no finality argument; labels/descriptions
    // must not hardcode Fast or Standard so CCTP finality display stays owned
    // by the corridor/status layers.
    for (const steps of [
      buildExecutionTimelineSteps(true, true),
      buildExecutionTimelineSteps(false, false),
      buildExecutionTimelineSteps(true, false),
    ]) {
      for (const step of steps) {
        expect(step.label).not.toMatch(/\bfast\b/i);
        expect(step.label).not.toMatch(/\bstandard\b/i);
        expect(step.description).not.toMatch(/\bfast\b/i);
        expect(step.description).not.toMatch(/\bstandard\b/i);
      }
    }
  });
});
