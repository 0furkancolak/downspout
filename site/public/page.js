const turkish = document.documentElement.lang === 'tr';

// The download for this computer comes first. An iPad calls itself a Mac, and Android names Linux.
const agent = navigator.userAgent;
const isPhone = /Android|iPhone|iPad/.test(agent) || (agent.includes('Macintosh') && navigator.maxTouchPoints > 1);
const system = isPhone ? undefined : ['Windows', 'Mac', 'Linux'].find((name) => agent.includes(name));
for (const button of document.querySelectorAll('.button')) button.hidden = button.dataset.system !== system;

// Pictures open above the page. A tap on the open picture switches between the fitted and the full size, everything else closes it.
const viewer = document.createElement('dialog');
const close = document.createElement('button');
close.type = 'button';
close.textContent = turkish ? 'Kapat' : 'Close';
const large = document.createElement('img');
viewer.append(large, close);
document.body.append(viewer);

large.addEventListener('click', (event) => {
  event.stopPropagation();
  viewer.classList.toggle('whole');
});
viewer.addEventListener('click', () => viewer.close());
viewer.addEventListener('close', () => viewer.classList.remove('whole'));

for (const link of document.querySelectorAll('a.shot')) {
  link.addEventListener('click', (event) => {
    if (event.metaKey || event.ctrlKey || event.shiftKey) return;
    event.preventDefault();
    large.src = link.href;
    large.alt = link.firstElementChild.alt;
    viewer.showModal();
  });
}
