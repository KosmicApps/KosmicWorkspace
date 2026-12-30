# Removes empty folders, and the KosmicApps package repository with the last app that uses it.
if [ "$1" = 0 ]; then
    # The package owns its files but not their folders.
    rmdir /usr/lib/kosmic-workspace/locales /usr/lib/kosmic-workspace /usr/share/kosmic-workspace /usr/share/licenses/kosmic-workspace 2>/dev/null
    for app in /usr/share/*/kosmicapps.repo; do
        [ -e "$app" ] && exit 0
    done
    rm -f /etc/yum.repos.d/kosmicapps.repo /etc/zypp/repos.d/kosmicapps.repo
fi
exit 0
