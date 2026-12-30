package com.romcomp.app;

import android.os.Bundle;

/** Choices in the console picker, each mapped to a native encoder format. */
enum Conversion {
    PSP("PSP · ISO → CSO", "cso"),
    PLAYSTATION("PlayStation 1 · CUE + BIN → CHD", "chd-cd"),
    PLAYSTATION_2_CD("PlayStation 2 CD · CUE + BIN → CHD", "chd-cd"),
    PLAYSTATION_2_DVD("PlayStation 2 DVD · ISO → CHD", "chd-dvd"),
    SEGA_CD("Sega CD · CUE + BIN → CHD", "chd-cd"),
    SATURN("Sega Saturn · CUE + BIN → CHD", "chd-cd"),
    GAMECUBE("Nintendo GameCube · ISO → RVZ", "rvz"),
    WII("Nintendo Wii · ISO → RVZ", "rvz"),
    ARCADE("Arcade · ROM or ZIP → ZIP", "zip"),
    CARTRIDGE("Cartridge ROM · ROM or ZIP → ZIP", "zip"),
    SOLID_ARCHIVE("ROM collection · Files → solid 7z", "7z"),
    OTHER_CD("Other CD · CUE + BIN → CHD", "chd-cd"),
    OTHER_DVD("Other DVD · ISO → CHD", "chd-dvd");

    private final String label;
    final String format;

    Conversion(String label, String format) {
        this.label = label;
        this.format = format;
    }

    @Override public String toString() { return label; }

    static Conversion restore(Bundle state) {
        String key = state.getString("conversionSelection");
        if (key != null) {
            for (Conversion option : values()) {
                if (option.name().equals(key)) return option;
            }
        }
        switch (state.getInt("formatSelection", 0)) {
            case 1: return OTHER_DVD;
            case 2: return OTHER_CD;
            case 3: return GAMECUBE;
            case 4: return ARCADE;
            case 5: return SOLID_ARCHIVE;
            default: return PSP;
        }
    }
}
