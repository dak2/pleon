class Ppu
  def initialize
    @map = [nil, [true, false, 3]]
    @visible = false
    @enabled = false
    @active = false
  end

  def step(show)
    @enabled = show
    @visible ||= @map.clear if show
    @active = @enabled && @visible
    p @active
    if @active && (s = @map[1])
      p s
    end
    q = show && 5
    p q
  end
end

ppu = Ppu.new
ppu.step(false)
ppu.step(true)
