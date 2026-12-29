// Plays a recorded register stream on ymfm and writes its raw output samples.
// Built and run by mod.rs next to the ymfm sources that MAME ships. The player
// neither contains nor needs this program.
#include "ymfm_opm.h"
#include "ymfm_opn.h"

#include <cstdio>
#include <vector>

using bytes = std::vector<uint8_t>;

struct board : ymfm::ymfm_interface
{
	bytes rom[2];
	int32_t left[2] = { -1, -1 };

	void ymfm_set_timer(uint32_t timer, int32_t clocks) override { left[timer] = clocks; }
	uint8_t ymfm_external_read(ymfm::access_class type, uint32_t address) override
	{
		if (type != ymfm::ACCESS_ADPCM_A && type != ymfm::ACCESS_ADPCM_B)
			return 0;
		bytes const &data = rom[type == ymfm::ACCESS_ADPCM_B && !rom[1].empty()];
		return data.empty() ? 0 : data[(address & 0xffffff) % data.size()];
	}
	void advance(int32_t clocks)
	{
		for (int timer = 0; timer < 2; timer++)
			if (left[timer] > 0 && (left[timer] -= clocks) <= 0)
				m_engine->engine_timer_expired(timer);
	}
};

static uint32_t number(FILE *in)
{
	uint8_t b[4];
	if (fread(b, 1, 4, in) != 4)
		exit(2);
	return b[0] | b[1] << 8 | b[2] << 16 | uint32_t(b[3]) << 24;
}

template<class Chip>
static int play(board &host, Chip &chip, int32_t clocks, FILE *in)
{
	chip.reset();
	for (;;)
	{
		for (uint32_t wait = number(in); wait != 0; wait--)
		{
			typename Chip::output_data out;
			chip.generate(&out);
			for (int32_t value : out.data)
			{
				int16_t sample = value;
				if (sample != value)
					return 3;
				fwrite(&sample, 2, 1, stdout);
			}
			host.advance(clocks);
		}
		int const port = getc(in), data = getc(in);
		if (port == 0xff)
			return 0;
		if (data == EOF)
			return 2;
		chip.write(port, data);
	}
}

int main()
{
	board host;
	int const type = getc(stdin);
	for (bytes &rom : host.rom)
	{
		rom.resize(number(stdin));
		if (fread(rom.data(), 1, rom.size(), stdin) != rom.size())
			return 2;
	}
	if (type == 1)
	{
		ymfm::ym2151 chip(host);
		return play(host, chip, 64, stdin);
	}
	ymfm::ym2610 chip(host);
	chip.set_fidelity(ymfm::OPN_FIDELITY_MED); // as MAME does
	return play(host, chip, 144, stdin);
}
