export type AnsiSegment = {
	text: string;
	style: string;
};

type AnsiState = {
	fg?: string;
	bg?: string;
	bold: boolean;
	dim: boolean;
	italic: boolean;
	underline: boolean;
	inverse: boolean;
	strikethrough: boolean;
};

const COLOR_NAMES = ['black', 'red', 'green', 'yellow', 'blue', 'magenta', 'cyan', 'white'] as const;

function ansiColor(index: number): string {
	if (index < 8) return `var(--ansi-${COLOR_NAMES[index]})`;
	if (index < 16) return `var(--ansi-bright-${COLOR_NAMES[index - 8]})`;
	if (index < 232) {
		const cube = index - 16;
		const steps = [0, 95, 135, 175, 215, 255];
		const red = steps[Math.floor(cube / 36)];
		const green = steps[Math.floor((cube % 36) / 6)];
		const blue = steps[cube % 6];
		return `rgb(${red} ${green} ${blue})`;
	}
	const gray = 8 + (index - 232) * 10;
	return `rgb(${gray} ${gray} ${gray})`;
}

function styleFor(state: AnsiState): string {
	let fg = state.fg;
	let bg = state.bg;
	if (state.inverse) {
		[fg, bg] = [bg ?? 'var(--bg)', fg ?? 'var(--text)'];
	}
	const styles: string[] = [];
	if (fg) styles.push(`color:${fg}`);
	if (bg) styles.push(`background-color:${bg}`);
	if (state.bold) styles.push('font-weight:700');
	if (state.dim) styles.push('opacity:0.65');
	if (state.italic) styles.push('font-style:italic');
	const decorations: string[] = [];
	if (state.underline) decorations.push('underline');
	if (state.strikethrough) decorations.push('line-through');
	if (decorations.length > 0) styles.push(`text-decoration:${decorations.join(' ')}`);
	return styles.join(';');
}

function applySgr(state: AnsiState, params: string): AnsiState {
	const next: AnsiState = { ...state };
	const tokens = params === '' ? ['0'] : params.replaceAll(':', ';').split(';');
	for (let index = 0; index < tokens.length; index += 1) {
		const code = Number.parseInt(tokens[index] || '0', 10);
		if (Number.isNaN(code)) continue;
		if (code === 0) {
			next.fg = undefined;
			next.bg = undefined;
			next.bold = false;
			next.dim = false;
			next.italic = false;
			next.underline = false;
			next.inverse = false;
			next.strikethrough = false;
		} else if (code === 1) {
			next.bold = true;
		} else if (code === 2) {
			next.dim = true;
		} else if (code === 3) {
			next.italic = true;
		} else if (code === 4) {
			next.underline = true;
		} else if (code === 7) {
			next.inverse = true;
		} else if (code === 9) {
			next.strikethrough = true;
		} else if (code === 22) {
			next.bold = false;
			next.dim = false;
		} else if (code === 23) {
			next.italic = false;
		} else if (code === 24) {
			next.underline = false;
		} else if (code === 27) {
			next.inverse = false;
		} else if (code === 29) {
			next.strikethrough = false;
		} else if (code >= 30 && code <= 37) {
			next.fg = ansiColor(code - 30);
		} else if (code === 39) {
			next.fg = undefined;
		} else if (code >= 40 && code <= 47) {
			next.bg = ansiColor(code - 40);
		} else if (code === 49) {
			next.bg = undefined;
		} else if (code >= 90 && code <= 97) {
			next.fg = ansiColor(code - 90 + 8);
		} else if (code >= 100 && code <= 107) {
			next.bg = ansiColor(code - 100 + 8);
		} else if (code === 38 || code === 48) {
			const target = code === 38 ? 'fg' : 'bg';
			const mode = Number.parseInt(tokens[index + 1] ?? '', 10);
			if (mode === 5) {
				const color = Number.parseInt(tokens[index + 2] ?? '', 10);
				if (color >= 0 && color <= 255) next[target] = ansiColor(color);
				index += 2;
			} else if (mode === 2) {
				const red = Number.parseInt(tokens[index + 2] ?? '', 10);
				const green = Number.parseInt(tokens[index + 3] ?? '', 10);
				const blue = Number.parseInt(tokens[index + 4] ?? '', 10);
				if (
					red >= 0 &&
					red <= 255 &&
					green >= 0 &&
					green <= 255 &&
					blue >= 0 &&
					blue <= 255
				) {
					next[target] = `rgb(${red} ${green} ${blue})`;
				}
				index += 4;
			}
		}
	}
	return next;
}

export function colorizeAnsi(input: string): AnsiSegment[] {
	const segments: AnsiSegment[] = [];
	let state: AnsiState = {
		bold: false,
		dim: false,
		italic: false,
		underline: false,
		inverse: false,
		strikethrough: false
	};
	let buffer = '';
	let index = 0;

	const flush = () => {
		if (!buffer) return;
		segments.push({ text: buffer, style: styleFor(state) });
		buffer = '';
	};

	while (index < input.length) {
		const char = input[index];
		if (char !== '\x1b') {
			buffer += char;
			index += 1;
			continue;
		}
		const next = input[index + 1];
		if (next === '[') {
			let end = index + 2;
			while (end < input.length) {
				const code = input.charCodeAt(end);
				if (code >= 0x40 && code <= 0x7e) break;
				end += 1;
			}
			if (end >= input.length) break;
			const final = input[end];
			const params = input.slice(index + 2, end);
			index = end + 1;
			if (final === 'm') {
				const updated = applySgr(state, params);
				if (styleFor(updated) !== styleFor(state)) flush();
				state = updated;
			}
		} else if (next === ']') {
			let end = index + 2;
			while (end < input.length) {
				if (input.charCodeAt(end) === 0x07) {
					end += 1;
					break;
				}
				if (input[end] === '\x1b' && input[end + 1] === '\\') {
					end += 2;
					break;
				}
				end += 1;
			}
			index = end;
		} else if (next && '()*+-/.,#%'.includes(next)) {
			index += 3;
		} else if (next) {
			index += 2;
		} else {
			index += 1;
		}
	}
	flush();
	return segments;
}
