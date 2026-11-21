<script lang="ts">
	import type { LeakOut, PromptDetail } from '#lib/api/types.ts';
	import { excerpt, fieldPath, spotSentence, spotText } from '#lib/leaks/spot.ts';
	import { SpotRequest } from '#lib/leaks/spot.svelte.ts';
	import Button from '#lib/ui/Button.svelte';

	/**
	 * Where a possible leak is in its turn: how it got there (which tool, its command or file, input
	 * or output), the text around it with the value marked, and a way to the whole event.
	 */
	let {
		leak,
		turn,
		onopenevent
	}: {
		leak: LeakOut;
		/** The turn the reader shows: the text is read from it. */
		turn: Pick<PromptDetail, 'prompt' | 'events'>;
		/** Show the event in the Events tab. */
		onopenevent?: (event: number) => void;
	} = $props();

	// Asked once per finding: the page's reloads hand in the same finding again (SpotRequest).
	const request = new SpotRequest();
	const inAnswer = $derived(leak.place === 'answer');
	$effect(() => {
		if (!inAnswer) request.ask(leak.id);
	});
	const spot = $derived(request.spot);
	const failed = $derived(request.failed);
	const found = $derived(spot && spotText(spot, turn));
	const shown = $derived(spot && found ? excerpt(found.text, spot.start, spot.end) : null);
</script>

<div class="spot">
	{#if inAnswer}
		<p class="muted">It is in the agent’s answer, shown below.</p>
	{:else if spot && found && shown}
		<p class="how">
			{spotSentence(spot, found.event)}
			{#if spot.pointer}<span class="field">in {fieldPath(spot.pointer)}</span>{/if}
		</p>
		<pre class="excerpt"><code>{shown.before}<mark>{shown.value}</mark>{shown.after}</code></pre>
		{#if found.event && onopenevent}
			{@const event = found.event.id}
			<div>
				<Button size="sm" variant="ghost" onclick={() => onopenevent(event)}>
					Show the whole event
				</Button>
			</div>
		{/if}
	{:else if failed || spot}
		<p class="muted">It is no longer where it was found in this turn.</p>
	{:else}
		<p class="muted">Looking for it…</p>
	{/if}
</div>

<style>
	.spot {
		display: grid;
		gap: var(--space-2);
		min-width: 0;
	}

	.how {
		color: var(--color-text);
	}

	.field,
	.muted {
		color: var(--color-text-secondary);
	}

	.field {
		margin-left: var(--space-1);
		font-size: var(--text-xs);
	}

	.excerpt {
		max-height: 12rem;
		overflow: auto;
		margin: 0;
		padding: var(--space-2) var(--space-3);
		border-radius: var(--radius-sm);
		background: var(--color-surface);
		font-family: var(--font-mono);
		font-size: var(--text-xs);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}

	mark {
		padding: 0 2px;
		border-radius: 2px;
		background: var(--color-warning-border);
		box-shadow: 0 0 0 1px var(--color-warning-solid);
		color: var(--color-text);
		font-weight: 600;
	}
</style>
