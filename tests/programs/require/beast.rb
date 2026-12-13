class Beast
  def initialize(name)
    @name = name
  end

  def sound
    "..."
  end

  def intro
    "#{@name} says #{sound}"
  end
end
