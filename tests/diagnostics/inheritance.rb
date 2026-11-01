class Animal
  def initialize(name)
    @name = name
  end

  def speak
    super
  end

  def legs(extra)
    4 + extra
  end
end

class Dog < Animal
  def initialize(name, tricks)
    super(name)
    @tricks = tricks
  end

  def speak
    "woof"
  end
end

class Puppy < Dog
  def initialize(name)
    super
  end
end

class Cat
  def speak
    "meow"
  end
end

class Fish < Dog
end

puts Animal.new("a").speak
