import { api } from '@lunarstorm/api';

const note = document.querySelector<HTMLTextAreaElement>('#note')!;
const status = document.querySelector<HTMLSpanElement>('#status')!;

// `note.txt` lives in the app's first `fs` root (lunar.project.json, permissions.fs).
api.fs.readText('note.txt').then(
  (text) => (note.value = text),
  () => (status.textContent = 'new note'),
);

document.querySelector('#save')!.addEventListener('click', async () => {
  try {
    await api.fs.writeText('note.txt', note.value);
    status.textContent = 'saved';
  } catch (error) {
    status.textContent = `not saved: ${(error as { code?: string }).code ?? error}`;
  }
});
