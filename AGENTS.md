# Working in this repository

After changing repository files, run relevant checks and commit the changes to Git. Keep unrelated existing changes out of the commit.

Use numbered lists in user-facing responses and keep them concise. Put temporary files under .local, not /tmp.

Keep generated views inside the shared light desktop shell (`renderers/desktop.js`). Register new views in `renderers/views.json`, install the desktop shell, and open the new view with `api.desktop.open(id)` so Back/Forward history remains available. Keep the top taskbar, local clock, light theme, and rounded corners.
