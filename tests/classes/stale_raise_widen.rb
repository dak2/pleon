class WidenBase
  def +(n)
    WidenSub.new
  end
end

class WidenSub < WidenBase
  def only
    "only"
  end
end

class WidenOther
  def +(n)
    WidenBase.new
  end
end

class WidenBox
  def initialize
    @b = WidenBase.new
    @u = WidenBase.new
  end

  def reset
    @b = WidenBase.new
  end

  def stale
    @b += 1
    reset
    @b.only
  rescue NoMethodError
    "stale"
  end

  def widened
    @u += 1
  end
end

box = WidenBox.new
puts box.stale
box.widened
p :end
