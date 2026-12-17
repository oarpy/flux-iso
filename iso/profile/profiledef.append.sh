
# --- flux-iso overlay ---
iso_name="flux-iso"
iso_label="FLUX_ISO_$(date --date="@${SOURCE_DATE_EPOCH:-$(date +%s)}" +%Y%m)"
iso_publisher="Flux <https://github.com/oarpy/flux-iso>"
iso_application="Flux installer (Arch Linux / CachyOS)"
file_permissions+=(
  ["/usr/local/bin/flux-iso"]="0:0:755"
  ["/usr/local/bin/flux-iso-session"]="0:0:755"
  ["/usr/share/flux-iso/firstboot/flux-firstboot"]="0:0:755"
)
