package com.nectada.ui

import androidx.annotation.DrawableRes
import com.nectada.R
import com.nectada.net.StratagemDir

enum class Hd2Category(val label: String) {
    ALL("ALL"),
    MISSION("MISSION"),
    ORBITAL("ORBITAL"),
    EAGLE("EAGLE"),
    BUZZARD("BUZZARD"),
    SUPPORT("SUPPORT"),
    DEFENSIVE("DEFENSIVE")
}

data class Hd2StratagemDef(
    val id: String,
    val name: String,
    val category: Hd2Category,
    val subcategory: String,
    val sequence: List<StratagemDir>,
    val arrowsText: String,
    val wasdText: String,
    @DrawableRes val iconRes: Int
) {
    val transmitDurationMs: Long
        get() = (sequence.size * 98L + 80L).coerceAtLeast(350L)
}

/**
 * Complete Helldivers 2 Stratagem catalog generated from helldivers.wiki.gg.
 * Contains 123 stratagems with lightweight OLED-tuned VectorDrawable icons.
 */
object Hd2StratagemCatalog {
    const val MAX_DOCK_SLOTS = 8

    val defaultLoadoutIds: List<String> = listOf(
        "reinforce",
        "nux_223_hellbomb",
        "buzzard_napalm_barrage",
        "buzzard_mini_nuke_strike"
    )

    val all: List<Hd2StratagemDef> = listOf(
        Hd2StratagemDef(
            id = "orbital_confetti",
            name = "Orbital Confetti",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "→ ↓ ↓ ↑ ↑ ↓ ↓ ↑ ↑",
            wasdText = "D S S W W S S W W",
            iconRes = R.drawable.ic_hd2_orbital_confetti
        ),
        Hd2StratagemDef(
            id = "orbital_gatling_barrage",
            name = "Orbital Gatling Barrage",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "→ ↓ ← ↑ ↑",
            wasdText = "D S A W W",
            iconRes = R.drawable.ic_hd2_orbital_gatling_barrage
        ),
        Hd2StratagemDef(
            id = "orbital_gas_strike",
            name = "Orbital Gas Strike",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.RIGHT),
            arrowsText = "→ → ↓ →",
            wasdText = "D D S D",
            iconRes = R.drawable.ic_hd2_orbital_gas_strike
        ),
        Hd2StratagemDef(
            id = "orbital_120mm_he_barrage",
            name = "Orbital 120mm HE Barrage",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN),
            arrowsText = "→ → ↓ ← → ↓",
            wasdText = "D D S A D S",
            iconRes = R.drawable.ic_hd2_orbital_120mm_he_barrage
        ),
        Hd2StratagemDef(
            id = "orbital_airburst_strike",
            name = "Orbital Airburst Strike",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.RIGHT),
            arrowsText = "→ → →",
            wasdText = "D D D",
            iconRes = R.drawable.ic_hd2_orbital_airburst_strike
        ),
        Hd2StratagemDef(
            id = "orbital_smoke_strike",
            name = "Orbital Smoke Strike",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "→ → ↓ ↑",
            wasdText = "D D S W",
            iconRes = R.drawable.ic_hd2_orbital_smoke_strike
        ),
        Hd2StratagemDef(
            id = "orbital_ems_strike",
            name = "Orbital EMS Strike",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.DOWN),
            arrowsText = "→ → ← ↓",
            wasdText = "D D A S",
            iconRes = R.drawable.ic_hd2_orbital_ems_strike
        ),
        Hd2StratagemDef(
            id = "orbital_380mm_he_barrage",
            name = "Orbital 380mm HE Barrage",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "→ ↓ ↑ ↑ ← ↓ ↓",
            wasdText = "D S W W A S S",
            iconRes = R.drawable.ic_hd2_orbital_380mm_he_barrage
        ),
        Hd2StratagemDef(
            id = "orbital_walking_barrage",
            name = "Orbital Walking Barrage",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN),
            arrowsText = "→ ↓ → ↓ → ↓",
            wasdText = "D S D S D S",
            iconRes = R.drawable.ic_hd2_orbital_walking_barrage
        ),
        Hd2StratagemDef(
            id = "orbital_laser",
            name = "Orbital Laser",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN),
            arrowsText = "→ ↓ ↑ → ↓",
            wasdText = "D S W D S",
            iconRes = R.drawable.ic_hd2_orbital_laser
        ),
        Hd2StratagemDef(
            id = "orbital_napalm_barrage",
            name = "Orbital Napalm Barrage",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.UP),
            arrowsText = "→ → ↓ ← → ↑",
            wasdText = "D D S A D W",
            iconRes = R.drawable.ic_hd2_orbital_napalm_barrage
        ),
        Hd2StratagemDef(
            id = "orbital_railcannon_strike",
            name = "Orbital Railcannon Strike",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.RIGHT),
            arrowsText = "→ ↑ ↓ ↓ →",
            wasdText = "D W S S D",
            iconRes = R.drawable.ic_hd2_orbital_railcannon_strike
        ),
        Hd2StratagemDef(
            id = "orbital_precision_strike",
            name = "Orbital Precision Strike",
            category = Hd2Category.ORBITAL,
            subcategory = "ORBITAL",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.UP),
            arrowsText = "→ → ↑",
            wasdText = "D D W",
            iconRes = R.drawable.ic_hd2_orbital_precision_strike
        ),
        Hd2StratagemDef(
            id = "eagle_fly_by",
            name = "Eagle Fly By",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↑ ↓ ↓ ↑ ↑ ↓ ↓ ↑ ↑",
            wasdText = "W S S W W S S W W",
            iconRes = R.drawable.ic_hd2_eagle_fly_by
        ),
        Hd2StratagemDef(
            id = "eagle_strafing_run",
            name = "Eagle Strafing Run",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.RIGHT),
            arrowsText = "↑ → →",
            wasdText = "W D D",
            iconRes = R.drawable.ic_hd2_eagle_strafing_run
        ),
        Hd2StratagemDef(
            id = "eagle_airstrike",
            name = "Eagle Airstrike",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.RIGHT),
            arrowsText = "↑ → ↓ →",
            wasdText = "W D S D",
            iconRes = R.drawable.ic_hd2_eagle_airstrike
        ),
        Hd2StratagemDef(
            id = "eagle_cluster_bomb",
            name = "Eagle Cluster Bomb",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.RIGHT),
            arrowsText = "↑ → ↓ ↓ →",
            wasdText = "W D S S D",
            iconRes = R.drawable.ic_hd2_eagle_cluster_bomb
        ),
        Hd2StratagemDef(
            id = "eagle_smoke_strike",
            name = "Eagle Smoke Strike",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.DOWN),
            arrowsText = "↑ → ↑ ↓",
            wasdText = "W D W S",
            iconRes = R.drawable.ic_hd2_eagle_smoke_strike
        ),
        Hd2StratagemDef(
            id = "eagle_gas_airstrike",
            name = "Eagle Gas Airstrike",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↑ → ← →",
            wasdText = "W D A D",
            iconRes = R.drawable.ic_hd2_eagle_gas_airstrike
        ),
        Hd2StratagemDef(
            id = "eagle_napalm_airstrike",
            name = "Eagle Napalm Airstrike",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "↑ → ↓ ↑",
            wasdText = "W D S W",
            iconRes = R.drawable.ic_hd2_eagle_napalm_airstrike
        ),
        Hd2StratagemDef(
            id = "eagle_110mm_rocket_pods",
            name = "Eagle 110mm Rocket Pods",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.LEFT),
            arrowsText = "↑ → ↑ ←",
            wasdText = "W D W A",
            iconRes = R.drawable.ic_hd2_eagle_110mm_rocket_pods
        ),
        Hd2StratagemDef(
            id = "eagle_500kg_bomb",
            name = "Eagle 500kg Bomb",
            category = Hd2Category.EAGLE,
            subcategory = "EAGLE",
            sequence = listOf(StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↑ → ↓ ↓ ↓",
            wasdText = "W D S S S",
            iconRes = R.drawable.ic_hd2_eagle_500kg_bomb
        ),
        Hd2StratagemDef(
            id = "buzzard_mini_nuke_strike",
            name = "Buzzard Mini-Nuke Strike",
            category = Hd2Category.BUZZARD,
            subcategory = "BUZZARD",
            sequence = listOf(StratagemDir.UP, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↑ ← ↓ ↓ ↑ ↑",
            wasdText = "W A S S W W",
            iconRes = R.drawable.ic_hd2_buzzard_mini_nuke_strike
        ),
        Hd2StratagemDef(
            id = "buzzard_napalm_barrage",
            name = "Buzzard Napalm Barrage",
            category = Hd2Category.BUZZARD,
            subcategory = "BUZZARD",
            sequence = listOf(StratagemDir.UP, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↑ ← ← → ↓ ↓",
            wasdText = "W A A D S S",
            iconRes = R.drawable.ic_hd2_buzzard_napalm_barrage
        ),
        Hd2StratagemDef(
            id = "mg_43_machine_gun",
            name = "MG-43 Machine Gun",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "↓ ← ↓ ↑ →",
            wasdText = "S A S W D",
            iconRes = R.drawable.ic_hd2_mg_43_machine_gun
        ),
        Hd2StratagemDef(
            id = "eat_17_expendable_anti_tank",
            name = "EAT-17 Expendable Anti-Tank",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "↓ ↓ ← ↑ →",
            wasdText = "S S A W D",
            iconRes = R.drawable.ic_hd2_eat_17_expendable_anti_tank
        ),
        Hd2StratagemDef(
            id = "m_105_stalwart",
            name = "M-105 Stalwart",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.LEFT),
            arrowsText = "↓ ← ↓ ↑ ↑ ←",
            wasdText = "S A S W W A",
            iconRes = R.drawable.ic_hd2_m_105_stalwart
        ),
        Hd2StratagemDef(
            id = "las_98_laser_cannon",
            name = "LAS-98 Laser Cannon",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT),
            arrowsText = "↓ ← ↓ ↑ ←",
            wasdText = "S A S W A",
            iconRes = R.drawable.ic_hd2_las_98_laser_cannon
        ),
        Hd2StratagemDef(
            id = "apw_1_anti_materiel_rifle",
            name = "APW-1 Anti-Materiel Rifle",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.DOWN),
            arrowsText = "↓ ← → ↑ ↓",
            wasdText = "S A D W S",
            iconRes = R.drawable.ic_hd2_apw_1_anti_materiel_rifle
        ),
        Hd2StratagemDef(
            id = "gr_8_recoilless_rifle",
            name = "GR-8 Recoilless Rifle",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.LEFT),
            arrowsText = "↓ ← → → ←",
            wasdText = "S A D D A",
            iconRes = R.drawable.ic_hd2_gr_8_recoilless_rifle
        ),
        Hd2StratagemDef(
            id = "gl_21_grenade_launcher",
            name = "GL-21 Grenade Launcher",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.DOWN),
            arrowsText = "↓ ← ↑ ← ↓",
            wasdText = "S A W A S",
            iconRes = R.drawable.ic_hd2_gl_21_grenade_launcher
        ),
        Hd2StratagemDef(
            id = "flam_40_flamethrower",
            name = "FLAM-40 Flamethrower",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "↓ ← ↑ ↓ ↑",
            wasdText = "S A W S W",
            iconRes = R.drawable.ic_hd2_flam_40_flamethrower
        ),
        Hd2StratagemDef(
            id = "mg_206_heavy_machine_gun",
            name = "MG-206 Heavy Machine Gun",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↓ ← ↑ ↓ ↓",
            wasdText = "S A W S S",
            iconRes = R.drawable.ic_hd2_mg_206_heavy_machine_gun
        ),
        Hd2StratagemDef(
            id = "ac_8_autocannon",
            name = "AC-8 Autocannon",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "↓ ← ↓ ↑ ↑ →",
            wasdText = "S A S W W D",
            iconRes = R.drawable.ic_hd2_ac_8_autocannon
        ),
        Hd2StratagemDef(
            id = "arc_3_arc_thrower",
            name = "ARC-3 Arc Thrower",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.LEFT),
            arrowsText = "↓ → ↓ ↑ ← ←",
            wasdText = "S D S W A A",
            iconRes = R.drawable.ic_hd2_arc_3_arc_thrower
        ),
        Hd2StratagemDef(
            id = "las_99_quasar_cannon",
            name = "LAS-99 Quasar Cannon",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ↓ ↑ ← →",
            wasdText = "S S W A D",
            iconRes = R.drawable.ic_hd2_las_99_quasar_cannon
        ),
        Hd2StratagemDef(
            id = "rl_77_airburst_rocket_launcher",
            name = "RL-77 Airburst Rocket Launcher",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ↑ ↑ ← →",
            wasdText = "S W W A D",
            iconRes = R.drawable.ic_hd2_rl_77_airburst_rocket_launcher
        ),
        Hd2StratagemDef(
            id = "mls_4x_commando",
            name = "MLS-4X Commando",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.RIGHT),
            arrowsText = "↓ ← ↑ ↓ →",
            wasdText = "S A W S D",
            iconRes = R.drawable.ic_hd2_mls_4x_commando
        ),
        Hd2StratagemDef(
            id = "faf_14_spear",
            name = "FAF-14 Spear",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↓ ↓ ↑ ↓ ↓",
            wasdText = "S S W S S",
            iconRes = R.drawable.ic_hd2_faf_14_spear
        ),
        Hd2StratagemDef(
            id = "rs_422_railgun",
            name = "RS-422 Railgun",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ → ↓ ↑ ← →",
            wasdText = "S D S W A D",
            iconRes = R.drawable.ic_hd2_rs_422_railgun
        ),
        Hd2StratagemDef(
            id = "sta_x3_w_a_s_p_launcher",
            name = "StA-X3 W.A.S.P. Launcher",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.RIGHT),
            arrowsText = "↓ ↓ ↑ ↓ →",
            wasdText = "S S W S D",
            iconRes = R.drawable.ic_hd2_sta_x3_w_a_s_p_launcher
        ),
        Hd2StratagemDef(
            id = "amw_20_apex",
            name = "AMW-20 Apex",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.LEFT),
            arrowsText = "↓ ← ← ↑ ↓ ←",
            wasdText = "S A A W S A",
            iconRes = R.drawable.ic_hd2_amw_20_apex
        ),
        Hd2StratagemDef(
            id = "mgx_42_bullet_storm",
            name = "MGX-42 Bullet Storm",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.LEFT),
            arrowsText = "↓ ← ↓ → ↑ ←",
            wasdText = "S A S D W A",
            iconRes = R.drawable.ic_hd2_mgx_42_bullet_storm
        ),
        Hd2StratagemDef(
            id = "cqc_20_breaching_hammer",
            name = "CQC-20 Breaching Hammer",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.UP),
            arrowsText = "↓ ← → ← ↑",
            wasdText = "S A D A W",
            iconRes = R.drawable.ic_hd2_cqc_20_breaching_hammer
        ),
        Hd2StratagemDef(
            id = "plas_45_epoch",
            name = "PLAS-45 Epoch",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ← ↑ ← →",
            wasdText = "S A W A D",
            iconRes = R.drawable.ic_hd2_plas_45_epoch
        ),
        Hd2StratagemDef(
            id = "s_11_speargun",
            name = "S-11 Speargun",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "↓ → ↓ ← ↑ →",
            wasdText = "S D S A W D",
            iconRes = R.drawable.ic_hd2_s_11_speargun
        ),
        Hd2StratagemDef(
            id = "cqc_9_defoliation_tool",
            name = "CQC-9 Defoliation Tool",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.DOWN),
            arrowsText = "↓ ← → → ↓",
            wasdText = "S A D D S",
            iconRes = R.drawable.ic_hd2_cqc_9_defoliation_tool
        ),
        Hd2StratagemDef(
            id = "eat_411_leveller",
            name = "EAT-411 Leveller",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.DOWN),
            arrowsText = "↓ ↓ ← ↑ ↓",
            wasdText = "S S A W S",
            iconRes = R.drawable.ic_hd2_eat_411_leveller
        ),
        Hd2StratagemDef(
            id = "tx_41_sterilizer",
            name = "TX-41 Sterilizer",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.LEFT),
            arrowsText = "↓ ← ↑ ↓ ←",
            wasdText = "S A W S A",
            iconRes = R.drawable.ic_hd2_tx_41_sterilizer
        ),
        Hd2StratagemDef(
            id = "eat_700_expendable_napalm",
            name = "EAT-700 Expendable Napalm",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.LEFT),
            arrowsText = "↓ ↓ ← ↑ ←",
            wasdText = "S S A W A",
            iconRes = R.drawable.ic_hd2_eat_700_expendable_napalm
        ),
        Hd2StratagemDef(
            id = "gl_52_de_escalator",
            name = "GL-52 De-Escalator",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ → ↑ ← →",
            wasdText = "S D W A D",
            iconRes = R.drawable.ic_hd2_gl_52_de_escalator
        ),
        Hd2StratagemDef(
            id = "m_1000_maxigun",
            name = "M-1000 Maxigun",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↓ ← → ↓ ↑ ↑",
            wasdText = "S A D S W W",
            iconRes = R.drawable.ic_hd2_m_1000_maxigun
        ),
        Hd2StratagemDef(
            id = "s_40_k_meltagun",
            name = "40-K Meltagun",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.DOWN),
            arrowsText = "↓ ← ↑ ← ← ↓",
            wasdText = "S A W A A S",
            iconRes = R.drawable.ic_hd2_s_40_k_meltagun
        ),
        Hd2StratagemDef(
            id = "di_2_shield_piercer",
            name = "DI-2 Shield Piercer",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "↓ ↑ ← → ↓ ↑",
            wasdText = "S W A D S W",
            iconRes = R.drawable.ic_hd2_di_2_shield_piercer
        ),
        Hd2StratagemDef(
            id = "b_flam_80_cremator",
            name = "B/FLAM-80 Cremator",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↓ ↓ → ↓ ↑ ↑",
            wasdText = "S S D S W W",
            iconRes = R.drawable.ic_hd2_b_flam_80_cremator
        ),
        Hd2StratagemDef(
            id = "gl_28_belt_fed_grenade_launcher",
            name = "GL-28 Belt-Fed Grenade Launcher",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↓ ← ↑ ← ↑ ↑",
            wasdText = "S A W A W W",
            iconRes = R.drawable.ic_hd2_gl_28_belt_fed_grenade_launcher
        ),
        Hd2StratagemDef(
            id = "cqc_1_one_true_flag",
            name = "CQC-1 One True Flag",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.UP),
            arrowsText = "↓ ← → → ↑",
            wasdText = "S A D D W",
            iconRes = R.drawable.ic_hd2_cqc_1_one_true_flag
        ),
        Hd2StratagemDef(
            id = "las_44_nova",
            name = "LAS-44 Nova",
            category = Hd2Category.SUPPORT,
            subcategory = "WEAPON",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↓ ← → ↓ ↓",
            wasdText = "S A D S S",
            iconRes = R.drawable.ic_hd2_las_44_nova
        ),
        Hd2StratagemDef(
            id = "b_1_supply_pack",
            name = "B-1 Supply Pack",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN),
            arrowsText = "↓ ← ↓ ↑ ↑ ↓",
            wasdText = "S A S W W S",
            iconRes = R.drawable.ic_hd2_b_1_supply_pack
        ),
        Hd2StratagemDef(
            id = "lift_850_jump_pack",
            name = "LIFT-850 Jump Pack",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "↓ ↑ ↑ ↓ ↑",
            wasdText = "S W W S W",
            iconRes = R.drawable.ic_hd2_lift_850_jump_pack
        ),
        Hd2StratagemDef(
            id = "sh_20_ballistic_shield_backpack",
            name = "SH-20 Ballistic Shield Backpack",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT),
            arrowsText = "↓ ← ↓ ↓ ↑ ←",
            wasdText = "S A S S W A",
            iconRes = R.drawable.ic_hd2_sh_20_ballistic_shield_backpack
        ),
        Hd2StratagemDef(
            id = "ax_ar_23_guard_dog",
            name = "AX/AR-23 Guard Dog",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN),
            arrowsText = "↓ ↑ ← ↑ → ↓",
            wasdText = "S W A W D S",
            iconRes = R.drawable.ic_hd2_ax_ar_23_guard_dog
        ),
        Hd2StratagemDef(
            id = "ax_las_5_rover",
            name = "AX/LAS-5 Rover",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.RIGHT),
            arrowsText = "↓ ↑ ← ↑ → →",
            wasdText = "S W A W D D",
            iconRes = R.drawable.ic_hd2_ax_las_5_rover
        ),
        Hd2StratagemDef(
            id = "sh_32_shield_generator_pack",
            name = "SH-32 Shield Generator Pack",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ↑ ← → ← →",
            wasdText = "S W A D A D",
            iconRes = R.drawable.ic_hd2_sh_32_shield_generator_pack
        ),
        Hd2StratagemDef(
            id = "sh_51_directional_shield",
            name = "SH-51 Directional Shield",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↓ ↑ ← → ↑ ↑",
            wasdText = "S W A D W W",
            iconRes = R.drawable.ic_hd2_sh_51_directional_shield
        ),
        Hd2StratagemDef(
            id = "ax_flam_75_hot_dog",
            name = "AX/FLAM-75 Hot Dog",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.LEFT),
            arrowsText = "↓ ↑ ← ↑ ← ←",
            wasdText = "S W A W A A",
            iconRes = R.drawable.ic_hd2_ax_flam_75_hot_dog
        ),
        Hd2StratagemDef(
            id = "b_100_portable_hellbomb",
            name = "B-100 Portable Hellbomb",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↓ → ↑ ↑ ↑",
            wasdText = "S D W W W",
            iconRes = R.drawable.ic_hd2_b_100_portable_hellbomb
        ),
        Hd2StratagemDef(
            id = "ax_arc_3_k_9",
            name = "AX/ARC-3 K-9",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.LEFT),
            arrowsText = "↓ ↑ ← ↑ → ←",
            wasdText = "S W A W D A",
            iconRes = R.drawable.ic_hd2_ax_arc_3_k_9
        ),
        Hd2StratagemDef(
            id = "lift_860_hover_pack",
            name = "LIFT-860 Hover Pack",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ↑ ↑ ↓ ← →",
            wasdText = "S W W S A D",
            iconRes = R.drawable.ic_hd2_lift_860_hover_pack
        ),
        Hd2StratagemDef(
            id = "ax_tx_13_dog_breath",
            name = "AX/TX-13 Dog Breath",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.UP),
            arrowsText = "↓ ↑ ← ↑ → ↑",
            wasdText = "S W A W D W",
            iconRes = R.drawable.ic_hd2_ax_tx_13_dog_breath
        ),
        Hd2StratagemDef(
            id = "lift_182_warp_pack",
            name = "LIFT-182 Warp Pack",
            category = Hd2Category.SUPPORT,
            subcategory = "BACKPACK",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ← → ↓ ← →",
            wasdText = "S A D S A D",
            iconRes = R.drawable.ic_hd2_lift_182_warp_pack
        ),
        Hd2StratagemDef(
            id = "b_md_c4_pack",
            name = "B/MD C4 Pack",
            category = Hd2Category.SUPPORT,
            subcategory = "UTILITY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.UP),
            arrowsText = "↓ → ↑ ↑ → ↑",
            wasdText = "S D W W D W",
            iconRes = R.drawable.ic_hd2_b_md_c4_pack
        ),
        Hd2StratagemDef(
            id = "ms_11_solo_silo",
            name = "MS-11 Solo Silo",
            category = Hd2Category.SUPPORT,
            subcategory = "UTILITY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↓ ↑ → ↓ ↓",
            wasdText = "S W D S S",
            iconRes = R.drawable.ic_hd2_ms_11_solo_silo
        ),
        Hd2StratagemDef(
            id = "bom_30_stone_burner",
            name = "BOM-30 Stone Burner",
            category = Hd2Category.SUPPORT,
            subcategory = "UTILITY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↓ → ↑ ↓ ↓",
            wasdText = "S D W S S",
            iconRes = R.drawable.ic_hd2_bom_30_stone_burner
        ),
        Hd2StratagemDef(
            id = "m_104_incinerator_frv",
            name = "M-104 Incinerator FRV",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "← ↓ → ← ↓ ↑ ↑",
            wasdText = "A S D A S W W",
            iconRes = R.drawable.ic_hd2_m_104_incinerator_frv
        ),
        Hd2StratagemDef(
            id = "td_110_maelstrom",
            name = "TD-110 Maelstrom",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "← ↓ → ↓ ← ↓ ↑ ← →",
            wasdText = "A S D S A S W A D",
            iconRes = R.drawable.ic_hd2_td_110_maelstrom
        ),
        Hd2StratagemDef(
            id = "exo_49_emancipator_exosuit",
            name = "EXO-49 Emancipator Exosuit",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "← ↓ → ↑ ← ↓ ↑",
            wasdText = "A S D W A S W",
            iconRes = R.drawable.ic_hd2_exo_49_emancipator_exosuit
        ),
        Hd2StratagemDef(
            id = "exo_45_patriot_exosuit",
            name = "EXO-45 Patriot Exosuit",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "← ↓ → ↑ ← ↓ ↓",
            wasdText = "A S D W A S S",
            iconRes = R.drawable.ic_hd2_exo_45_patriot_exosuit
        ),
        Hd2StratagemDef(
            id = "m_103_supply_frv",
            name = "M-103 Supply FRV",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "← ↓ ← ← ↓ ↑ →",
            wasdText = "A S A A S W D",
            iconRes = R.drawable.ic_hd2_m_103_supply_frv
        ),
        Hd2StratagemDef(
            id = "m_102_gunner_frv",
            name = "M-102 Gunner FRV",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "← ↓ → ↓ → ↓ ↑",
            wasdText = "A S D S D S W",
            iconRes = R.drawable.ic_hd2_m_102_gunner_frv
        ),
        Hd2StratagemDef(
            id = "td_220_bastion_mk_xvi",
            name = "TD-220 Bastion MK XVI",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "← ↓ → ↓ ← ↓ ↑ ↓ ↑",
            wasdText = "A S D S A S W S W",
            iconRes = R.drawable.ic_hd2_td_220_bastion_mk_xvi
        ),
        Hd2StratagemDef(
            id = "exo_55_breakthrough_exosuit",
            name = "EXO-55 Breakthrough Exosuit",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "← ↓ → ← → ↓ ↑",
            wasdText = "A S D A D S W",
            iconRes = R.drawable.ic_hd2_exo_55_breakthrough_exosuit
        ),
        Hd2StratagemDef(
            id = "exo_51_lumberer_exosuit",
            name = "EXO-51 Lumberer Exosuit",
            category = Hd2Category.SUPPORT,
            subcategory = "VEHICLE",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.UP),
            arrowsText = "← ↓ → ↑ → ← ↑",
            wasdText = "A S D W D A W",
            iconRes = R.drawable.ic_hd2_exo_51_lumberer_exosuit
        ),
        Hd2StratagemDef(
            id = "a_mg_43_machine_gun_sentry",
            name = "A/MG-43 Machine Gun Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.UP),
            arrowsText = "↓ ↑ → → ↑",
            wasdText = "S W D D W",
            iconRes = R.drawable.ic_hd2_a_mg_43_machine_gun_sentry
        ),
        Hd2StratagemDef(
            id = "a_g_16_gatling_sentry",
            name = "A/G-16 Gatling Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.LEFT),
            arrowsText = "↓ ↑ → ←",
            wasdText = "S W D A",
            iconRes = R.drawable.ic_hd2_a_g_16_gatling_sentry
        ),
        Hd2StratagemDef(
            id = "a_ac_8_autocannon_sentry",
            name = "A/AC-8 Autocannon Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.UP),
            arrowsText = "↓ ↑ → ↑ ← ↑",
            wasdText = "S W D W A W",
            iconRes = R.drawable.ic_hd2_a_ac_8_autocannon_sentry
        ),
        Hd2StratagemDef(
            id = "a_m_12_mortar_sentry",
            name = "A/M-12 Mortar Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.DOWN),
            arrowsText = "↓ ↑ → → ↓",
            wasdText = "S W D D S",
            iconRes = R.drawable.ic_hd2_a_m_12_mortar_sentry
        ),
        Hd2StratagemDef(
            id = "a_mls_4x_rocket_sentry",
            name = "A/MLS-4X Rocket Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.LEFT),
            arrowsText = "↓ ↑ → → ←",
            wasdText = "S W D D A",
            iconRes = R.drawable.ic_hd2_a_mls_4x_rocket_sentry
        ),
        Hd2StratagemDef(
            id = "a_arc_3_tesla_tower",
            name = "A/ARC-3 Tesla Tower",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ↑ → ↑ ← →",
            wasdText = "S W D W A D",
            iconRes = R.drawable.ic_hd2_a_arc_3_tesla_tower
        ),
        Hd2StratagemDef(
            id = "a_m_23_ems_mortar_sentry",
            name = "A/M-23 EMS Mortar Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.RIGHT),
            arrowsText = "↓ ↑ → ↓ →",
            wasdText = "S W D S D",
            iconRes = R.drawable.ic_hd2_a_m_23_ems_mortar_sentry
        ),
        Hd2StratagemDef(
            id = "a_las_98_laser_sentry",
            name = "A/LAS-98 Laser Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "↓ ↑ → ↓ ↑ →",
            wasdText = "S W D S W D",
            iconRes = R.drawable.ic_hd2_a_las_98_laser_sentry
        ),
        Hd2StratagemDef(
            id = "a_flam_40_flame_sentry",
            name = "A/FLAM-40 Flame Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↓ ↑ → ↓ ↑ ↑",
            wasdText = "S W D S W W",
            iconRes = R.drawable.ic_hd2_a_flam_40_flame_sentry
        ),
        Hd2StratagemDef(
            id = "a_gm_17_gas_mortar_sentry",
            name = "A/GM-17 Gas Mortar Sentry",
            category = Hd2Category.DEFENSIVE,
            subcategory = "SENTRY",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT),
            arrowsText = "↓ ↑ → ↓ ←",
            wasdText = "S W D S A",
            iconRes = R.drawable.ic_hd2_a_gm_17_gas_mortar_sentry
        ),
        Hd2StratagemDef(
            id = "md_6_anti_personnel_minefield",
            name = "MD-6 Anti-Personnel Minefield",
            category = Hd2Category.DEFENSIVE,
            subcategory = "EMPLACEMENT",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "↓ ← ↑ →",
            wasdText = "S A W D",
            iconRes = R.drawable.ic_hd2_md_6_anti_personnel_minefield
        ),
        Hd2StratagemDef(
            id = "md_i4_incendiary_mines",
            name = "MD-I4 Incendiary Mines",
            category = Hd2Category.DEFENSIVE,
            subcategory = "EMPLACEMENT",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.DOWN),
            arrowsText = "↓ ← ← ↓",
            wasdText = "S A A S",
            iconRes = R.drawable.ic_hd2_md_i4_incendiary_mines
        ),
        Hd2StratagemDef(
            id = "md_17_anti_tank_mines",
            name = "MD-17 Anti-Tank Mines",
            category = Hd2Category.DEFENSIVE,
            subcategory = "EMPLACEMENT",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↓ ← ↑ ↑",
            wasdText = "S A W W",
            iconRes = R.drawable.ic_hd2_md_17_anti_tank_mines
        ),
        Hd2StratagemDef(
            id = "fx_12_shield_generator_relay",
            name = "FX-12 Shield Generator Relay",
            category = Hd2Category.DEFENSIVE,
            subcategory = "EMPLACEMENT",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ↓ ← → ← →",
            wasdText = "S S A D A D",
            iconRes = R.drawable.ic_hd2_fx_12_shield_generator_relay
        ),
        Hd2StratagemDef(
            id = "e_mg_101_hmg_emplacement",
            name = "E/MG-101 HMG Emplacement",
            category = Hd2Category.DEFENSIVE,
            subcategory = "EMPLACEMENT",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.LEFT),
            arrowsText = "↓ ↑ ← → → ←",
            wasdText = "S W A D D A",
            iconRes = R.drawable.ic_hd2_e_mg_101_hmg_emplacement
        ),
        Hd2StratagemDef(
            id = "e_gl_21_grenadier_battlement",
            name = "E/GL-21 Grenadier Battlement",
            category = Hd2Category.DEFENSIVE,
            subcategory = "EMPLACEMENT",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ → ↓ ← →",
            wasdText = "S D S A D",
            iconRes = R.drawable.ic_hd2_e_gl_21_grenadier_battlement
        ),
        Hd2StratagemDef(
            id = "md_8_gas_mines",
            name = "MD-8 Gas Mines",
            category = Hd2Category.DEFENSIVE,
            subcategory = "EMPLACEMENT",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↓ ← ← →",
            wasdText = "S A A D",
            iconRes = R.drawable.ic_hd2_md_8_gas_mines
        ),
        Hd2StratagemDef(
            id = "e_at_12_anti_tank_emplacement",
            name = "E/AT-12 Anti-Tank Emplacement",
            category = Hd2Category.DEFENSIVE,
            subcategory = "EMPLACEMENT",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.RIGHT, StratagemDir.RIGHT),
            arrowsText = "↓ ↑ ← → → →",
            wasdText = "S W A D D D",
            iconRes = R.drawable.ic_hd2_e_at_12_anti_tank_emplacement
        ),
        Hd2StratagemDef(
            id = "buzzard_rearm",
            name = "Buzzard Rearm",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↑ ← ↓ → ↑ ↑",
            wasdText = "W A S D W W",
            iconRes = R.drawable.ic_hd2_buzzard_rearm
        ),
        Hd2StratagemDef(
            id = "eagle_rearm",
            name = "Eagle Rearm",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "↑ ↑ ← ↑ →",
            wasdText = "W W A W D",
            iconRes = R.drawable.ic_hd2_eagle_rearm
        ),
        Hd2StratagemDef(
            id = "call_in_super_destroyer",
            name = "Call In Super Destroyer",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.RIGHT),
            arrowsText = "↑ ↑ ↓ ↓ ← → ← →",
            wasdText = "W W S S A D A D",
            iconRes = R.drawable.ic_hd2_call_in_super_destroyer
        ),
        Hd2StratagemDef(
            id = "reinforce",
            name = "Reinforce",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.LEFT, StratagemDir.UP),
            arrowsText = "↑ ↓ → ← ↑",
            wasdText = "W S D A W",
            iconRes = R.drawable.ic_hd2_reinforce
        ),
        Hd2StratagemDef(
            id = "resupply",
            name = "Resupply",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT),
            arrowsText = "↓ ↓ ↑ →",
            wasdText = "S S W D",
            iconRes = R.drawable.ic_hd2_resupply
        ),
        Hd2StratagemDef(
            id = "sos_beacon",
            name = "SoS Beacon",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.UP),
            arrowsText = "↑ ↓ → ↑",
            wasdText = "W S D W",
            iconRes = R.drawable.ic_hd2_sos_beacon
        ),
        Hd2StratagemDef(
            id = "sssd_delivery",
            name = "SSSD Delivery",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↓ ↓ ↓ ↓ ↓ ↑ ↑",
            wasdText = "S S S S S W W",
            iconRes = R.drawable.ic_hd2_sssd_delivery
        ),
        Hd2StratagemDef(
            id = "cargo_container",
            name = "Cargo Container",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN),
            arrowsText = "↑ ↑ ↓ ↓ → ↓",
            wasdText = "W W S S D S",
            iconRes = R.drawable.ic_hd2_cargo_container
        ),
        Hd2StratagemDef(
            id = "upload_data",
            name = "Upload Data",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "← → ↑ ↑ ↑",
            wasdText = "A D W W W",
            iconRes = R.drawable.ic_hd2_upload_data
        ),
        Hd2StratagemDef(
            id = "tactical_video_camera",
            name = "Tactical Video Camera",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.UP),
            arrowsText = "→ ↓ ↓ ↑ ← ← ↑",
            wasdText = "D S S W A A W",
            iconRes = R.drawable.ic_hd2_tactical_video_camera
        ),
        Hd2StratagemDef(
            id = "tectonic_drill",
            name = "Tectonic Drill",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.DOWN),
            arrowsText = "↑ ↓ ↑ ↓ ↑ ↓",
            wasdText = "W S W S W S",
            iconRes = R.drawable.ic_hd2_tectonic_drill
        ),
        Hd2StratagemDef(
            id = "super_earth_flag",
            name = "Super Earth Flag",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "↓ ↑ ↓ ↑",
            wasdText = "S W S W",
            iconRes = R.drawable.ic_hd2_super_earth_flag
        ),
        Hd2StratagemDef(
            id = "nux_223_hellbomb",
            name = "NUX-223 Hellbomb",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP),
            arrowsText = "↓ ↑ ← ↓ ↑ → ↓ ↑",
            wasdText = "S W A S W D S W",
            iconRes = R.drawable.ic_hd2_nux_223_hellbomb
        ),
        Hd2StratagemDef(
            id = "seismic_probe",
            name = "Seismic Probe",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↑ ↑ ← → ↓ ↓",
            wasdText = "W W A D S S",
            iconRes = R.drawable.ic_hd2_seismic_probe
        ),
        Hd2StratagemDef(
            id = "seaf_artillery",
            name = "SEAF Artillery",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN),
            arrowsText = "→ ↑ ↑ ↓",
            wasdText = "D W W S",
            iconRes = R.drawable.ic_hd2_seaf_artillery
        ),
        Hd2StratagemDef(
            id = "activate_e_711_extraction_drill",
            name = "Activate E-711 Extraction Drill",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↓ ↓ ← ← ↓ ↓",
            wasdText = "S S A A S S",
            iconRes = R.drawable.ic_hd2_activate_e_711_extraction_drill
        ),
        Hd2StratagemDef(
            id = "reinforcement_pods",
            name = "Reinforcement Pods",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.UP, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "← → ↑ ↑ ↑",
            wasdText = "A D W W W",
            iconRes = R.drawable.ic_hd2_reinforcement_pods
        ),
        Hd2StratagemDef(
            id = "prospecting_drill",
            name = "Prospecting Drill",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "↓ ↓ ← → ↓ ↓",
            wasdText = "S S A D S S",
            iconRes = R.drawable.ic_hd2_prospecting_drill
        ),
        Hd2StratagemDef(
            id = "portable_comms_relay",
            name = "Portable Comms Relay",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.DOWN, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.DOWN),
            arrowsText = "↑ ↑ ↓ ↓ ← ← ↓",
            wasdText = "W W S S A A S",
            iconRes = R.drawable.ic_hd2_portable_comms_relay
        ),
        Hd2StratagemDef(
            id = "hive_breaker_drill",
            name = "Hive Breaker Drill",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "← ↑ ↓ → ↓ ↓",
            wasdText = "A W S D S S",
            iconRes = R.drawable.ic_hd2_hive_breaker_drill
        ),
        Hd2StratagemDef(
            id = "dark_fluid_vessel",
            name = "Dark Fluid Vessel",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.UP, StratagemDir.LEFT, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.UP, StratagemDir.UP),
            arrowsText = "↑ ← → ↓ ↑ ↑",
            wasdText = "W A D S W W",
            iconRes = R.drawable.ic_hd2_dark_fluid_vessel
        ),
        Hd2StratagemDef(
            id = "aquifer_drill",
            name = "Aquifer Drill",
            category = Hd2Category.MISSION,
            subcategory = "MISSION",
            sequence = listOf(StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.LEFT, StratagemDir.UP, StratagemDir.DOWN, StratagemDir.RIGHT, StratagemDir.DOWN, StratagemDir.DOWN),
            arrowsText = "← ← ← ↑ ↓ → ↓ ↓",
            wasdText = "A A A W S D S S",
            iconRes = R.drawable.ic_hd2_aquifer_drill
        )
    )

    val byId: Map<String, Hd2StratagemDef> = all.associateBy { it.id }

    fun resolveLoadout(ids: List<String>): List<Hd2StratagemDef> {
        val resolved = ids.mapNotNull { byId[it] }.distinctBy { it.id }.take(MAX_DOCK_SLOTS)
        return if (resolved.isNotEmpty()) resolved else defaultLoadoutIds.mapNotNull { byId[it] }
    }
}
