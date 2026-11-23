class ResetCounter
  def initialize(start)
    @start = start
    reset
  end

  def reset
    @count = @start
    clear_log
    @mode = @count > 0 ? :up : :down
  end

  def clear_log
    @log = []
  end

  def tick
    @count += 1
    @log << @count
    "#{@mode} #{@count} #{@log.size}"
  end
end

class ResetGauge
  def initialize(wide)
    setup(wide)
    @label = "g"
  end

  def setup(wide)
    if wide
      @width = 80
    else
      @width = 40
    end
    return if @width > 50
    @width += 1
  end

  def show
    "#{@label}#{@width}"
  end
end

class ResetChannel
  def initialize(rate)
    @rate = rate
    @level = 0
    @ready = false
  end

  def reset
    @level = @rate
    @ready = ready?
  end

  def ready?
    @level > 0
  end
end

class ResetPulse < ResetChannel
  def initialize(rate)
    super
    @duty = 2
    reset
  end

  def reset
    super
    @phase = @duty * 3
  end

  def ready?
    super && @duty > 1
  end

  def show
    "#{@level} #{@ready ? "on" : "off"} #{@phase}"
  end
end

puts ResetPulse.new(4).show
c = ResetCounter.new(2)
puts c.tick
c.reset
puts c.tick
puts ResetGauge.new(true).show
puts ResetGauge.new(false).show
