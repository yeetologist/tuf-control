icds=/run/opengl-driver/share/vulkan/icd.d
if [[ -n ${WAYLAND_DISPLAY:-} && -z ${VK_DRIVER_FILES:-}${VK_ICD_FILENAMES:-} && ${TUF_RENDERER:-auto} != native ]]; then
    for node in /sys/class/drm/renderD*; do
        if [[ -r $node/device/vendor && $(<"$node/device/vendor") == 0x1002 && -r /dev/dri/${node##*/} && -r $icds/radeon_icd.x86_64.json ]]; then
            export VK_DRIVER_FILES="$icds/radeon_icd.x86_64.json"
            break
        fi
    done
    if [[ ( -z ${VK_DRIVER_FILES:-} || ${TUF_RENDERER:-auto} == software ) && -r $icds/lvp_icd.x86_64.json ]]; then
        export VK_DRIVER_FILES="$icds/lvp_icd.x86_64.json"
    fi
fi
