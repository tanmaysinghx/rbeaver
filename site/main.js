{
  const split = document.getElementById('theme-split');
  const show = () => split.parentElement.style.setProperty('--x', split.value + '%');
  split.addEventListener('input', show);
  show();

  const copy = document.getElementById('copy');
  copy.addEventListener('click', async () => {
    const commands = document.getElementById('commands');
    try {
      await navigator.clipboard.writeText(commands.textContent);
      copy.textContent = 'Copied';
      setTimeout(() => (copy.textContent = 'Copy'), 2000);
    } catch {
      // no clipboard access: select the text so Ctrl+C works
      getSelection().selectAllChildren(commands);
    }
  });
}
