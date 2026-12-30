# Adds the KosmicApps package repository on a first install, so updates arrive with dnf or zypper.
# Every KosmicApps app shares the file, so no package can own it.
dir=/etc/yum.repos.d
[ -d /etc/zypp/repos.d ] && dir=/etc/zypp/repos.d
if [ "$1" = 1 ] && [ -d "$dir" ] && [ ! -e "$dir/kosmicapps.repo" ]; then
    cp /usr/share/kosmic-workspace/kosmicapps.repo "$dir/kosmicapps.repo" && chmod 644 "$dir/kosmicapps.repo"
fi
exit 0
