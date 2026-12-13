class Uo
  def used(x)
    x + 1
  end

  def named(x)
    x.nope
  end

  def never(x)
    x.nope
  end

  def self.never_either
    1 + "s"
  end
end

puts Uo.new.used(1)

