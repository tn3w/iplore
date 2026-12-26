// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

import (
	"fmt"
	"slices"
	"strconv"
	"strings"
)

var countries = strings.Fields(`
	AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN
	BO BQ BR BS BT BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ
	DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG GH GI GL
	GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM
	JO JP KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME
	MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP
	NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA SB SC SD
	SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF TG TH TJ TK TL TM TN TO
	TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS XK YE YT ZA ZM ZW
`)

// Rules decide who is blocked. With DryRun the servers only log it.
type Rules struct {
	BlockRisk     float64  `json:"block_risk,omitempty"`
	BlockService  []string `json:"block_service,omitempty"`
	BlockCountry  []string `json:"block_country,omitempty"`
	AllowCountry  []string `json:"allow_country,omitempty"`
	BlockCategory []string `json:"block_category,omitempty"`
	AllowProvider []string `json:"allow_provider,omitempty"`
	DryRun        bool     `json:"dry_run,omitempty"`
}

type list struct {
	values *[]string
	field  string
}

func (r *Rules) lists() map[string]list {
	return map[string]list{
		"block_service":  {&r.BlockService, "abuse.service"},
		"block_country":  {&r.BlockCountry, "place.country.code"},
		"allow_country":  {&r.AllowCountry, "place.country.code"},
		"block_category": {&r.BlockCategory, "network.operator.category"},
		"allow_provider": {&r.AllowProvider, "abuse.provider"},
	}
}

// Set changes the rule of this name, such as "block_country" to "AU" and "US".
// [Guard.Check] checks the values.
func (r *Rules) Set(name string, values ...string) (err error) {
	if name == "block_risk" {
		r.BlockRisk, err = parseRisk(strings.Join(values, ","))
		return err
	}

	list, found := r.lists()[name]
	if !found {
		return fmt.Errorf("unknown rule %q", name)
	}
	if len(values) == 0 {
		return fmt.Errorf("%s has no value", name)
	}
	*list.values = values
	return nil
}

func parseRisk(text string) (float64, error) {
	risk, err := strconv.ParseFloat(text, 64)
	if err != nil || !(risk > 0 && risk <= 1) {
		return 0, fmt.Errorf("block_risk %q must be a number in (0, 1]", text)
	}
	return risk, nil
}

func checkValues(name string, values, vocabulary []string) error {
	if strings.HasSuffix(name, "_country") {
		vocabulary = countries
	}
	for _, value := range values {
		if strings.TrimSpace(value) == "" {
			return fmt.Errorf("%s has an empty value", name)
		}
		if len(vocabulary) > 0 && !contains(vocabulary, value) {
			return fmt.Errorf("%s: unknown value %q", name, value)
		}
	}
	return nil
}

// BlockedBy returns the name of the rule that blocks an address, or "" if none does.
func (r *Rules) BlockedBy(info Info) string {
	if info.Service == "" && contains(r.AllowProvider, info.Provider) {
		return ""
	}
	isForeign := info.Country != "" && !contains(r.AllowCountry, info.Country)

	switch {
	case r.BlockRisk > 0 && info.Risk >= r.BlockRisk:
		return "block_risk"
	case contains(r.BlockService, info.Service):
		return "block_service"
	case contains(r.BlockCountry, info.Country):
		return "block_country"
	case contains(r.BlockCategory, info.Category):
		return "block_category"
	case len(r.AllowCountry) > 0 && isForeign:
		return "allow_country"
	}
	return ""
}

func contains(list []string, value string) bool {
	return value != "" && slices.ContainsFunc(list, func(item string) bool {
		return strings.EqualFold(item, value)
	})
}
