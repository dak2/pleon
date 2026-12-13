module Plus
  def f
    1
  end
end

module Init
  def initialize
    puts "init"
  end
end

class Base
  def f
    10
  end
end

class Derived < Base
  include Plus

  def f
    super + 100
  end
end

class Booted
  include Init

  def initialize
    @x = 1
    super
  end
end

puts Derived.new.f
Booted.new
