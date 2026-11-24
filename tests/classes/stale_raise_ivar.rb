class RaiseBase
  def +(n)
    RaiseDerived.new
  end
end

class RaiseDerived < RaiseBase
  def only
    1
  end
end

class RaiseHolder
  def initialize
    @x = RaiseBase.new
    @n = 0
  end

  def reset
    @x = RaiseBase.new
    true
  end

  def after_call
    @x += 1
    reset
    puts @x.only
  rescue NoMethodError
    puts "after_call"
  end

  def after_right_side
    if (@x += 1).only > 0 && reset
      puts @x.only
    end
  rescue NoMethodError
    puts "after_right_side"
  end

  def in_loop
    @x += 1
    while @n < 2
      puts @x.only
      reset
      @n += 1
    end
  rescue NoMethodError
    puts "in_loop"
  end

  def in_block
    @x += 1
    [1, 2].each do
      puts @x.only
      reset
    end
  rescue NoMethodError
    puts "in_block"
  end

  def after_rescue
    @x += 1
    begin
      reset
    rescue
      puts @x.only
    end
    puts @x.only
  rescue NoMethodError
    puts "after_rescue"
  end
end

h = RaiseHolder.new
h.reset
h.after_call
h.reset
h.after_right_side
h.reset
h.in_loop
h.reset
h.in_block
h.reset
h.after_rescue
