class OpWiden
  def initialize
    @v = 1
  end

  def widen
    @v += 0.5
    p @v
  end

  def reset
    @v = 3
  end

  def reset_after_widen
    @v += 0.25
    reset
    p @v + 1
  end
end

w = OpWiden.new
w.widen
w.reset_after_widen
