export type FileClipboard = {
	path: string;
	name: string;
	copy: boolean;
};

export const savedClipboard = $state<{ value: FileClipboard | null }>({ value: null });
