<script lang="ts">
	import { EditorView, basicSetup } from 'codemirror';
	import { EditorState } from '@codemirror/state';
	import { onMount } from 'svelte';

	type Props = {
		value: string;
		readOnly?: boolean;
		onchange: (value: string) => void;
	};

	let { value, readOnly = false, onchange }: Props = $props();
	let host: HTMLDivElement;
	let view: EditorView | undefined;

	onMount(() => {
		view = new EditorView({
			state: EditorState.create({
				doc: value,
				extensions: [
					basicSetup,
					EditorView.editable.of(!readOnly),
					EditorView.updateListener.of((update) => {
						if (update.docChanged) onchange(update.state.doc.toString());
					})
				]
			}),
			parent: host
		});
		return () => {
			view?.destroy();
			view = undefined;
		};
	});
</script>

<div class="file-editor" bind:this={host}></div>
